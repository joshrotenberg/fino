//! The loopback HTTP listener as an independent HTTP/1.1 peer sees it.

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use fino::{
    HttpLimits, InlineLanguage, InterruptHandle, Interrupted,
    mlua::{self, Lua},
};

#[path = "support/cpu.rs"]
mod cpu;

/// How long a test waits for something that a working listener does promptly
/// on any machine. It is shorter than the listener's idle and write timeouts,
/// which would otherwise end some waits that have gone wrong.
const TIMEOUT: Duration = Duration::from_secs(45);
/// How long a service may run in all.
const LIFETIME: Duration = Duration::from_secs(600);

/// Routes that cover each way a handler can finish an exchange.
const ROUTES: &str = r#"
local http = require("@fino/http")
local task = require("@fino/task")
local ctx = ...
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    local padded, quick = 0, 0
    local cache = {}
    local held = {}
    local gauging = false
    -- A table with one value that nothing else holds. It is gone once the
    -- collector has been through the heap.
    local function dropped(): {any}
        return setmetatable({{}}, {__mode = "v"}) :: any
    end
    local spun, streak, longest, relieved = 0, 0, 0, false
    report("url " .. server.url)
    while true do
        local exchange = server.accept()
        if exchange.target == "/cancel" then
            report("cancelling")
            scope.cancel()
            scope.wait()
        elseif exchange.target == "/pair" then
            -- One task answers two requests at once and waits for neither.
            local first = exchange.respond(200)
            first.write("one")
            local other = server.accept().respond(200)
            other.write("other")
            other.close()
            first.write(" two")
            first.close()
            continue
        elseif exchange.target == "/quick" then
            -- Answered here, so that the loop goes straight on to the next.
            quick += 1
            exchange.respond(200).close()
            continue
        elseif exchange.target == "/respawn" then
            -- From here on each task starts the next one before it has
            -- finished its own response.
            local function serve()
                local writer = server.accept().respond(200)
                writer.write("whole")
                scope.spawn(serve)
                writer.close()
            end
            scope.spawn(serve)
            exchange.respond(200).close()
            scope.wait(600)
        elseif exchange.target == "/late" then
            -- One response has begun when the listener closes, and the other
            -- begins afterwards with more than the listener may hold.
            local other = server.accept()
            exchange.respond(200).write("begun")
            server.close()
            local fields = {{name = "x-long", value = string.rep("x", 70000)}}
            local ok, reason = pcall(other.respond, 200, fields)
            report(`{ok} {reason}`)
            scope.wait(60)
        elseif exchange.target == "/shutdown" then
            local writer = exchange.respond(200)
            writer.write("bye")
            writer.close()
            server.close()
            report("shut down")
            scope.wait(60)
        end
        scope.spawn(function()
            local target = exchange.target
            if target == "/stream" then
                local writer = exchange.respond(200)
                assert(writer.write("first"))
                scope.wait(0.05)
                report("stream " .. tostring(writer.write("second")))
                writer.close()
            elseif target == "/large" then
                local writer = exchange.respond(200)
                local sent = writer.write(string.rep("0123456789abcdef", 256 * 1024))
                writer.close()
                report("large " .. tostring(sent))
            elseif target == "/timers" then
                local longest = 0
                for _ = 1, 50 do
                    local before = quick
                    scope.wait(0.001)
                    longest = math.max(longest, quick - before)
                end
                local writer = exchange.respond(200)
                writer.write(tostring(longest))
                writer.close()
            elseif target == "/empty" then
                exchange.respond(204).close()
            elseif target == "/abandon" then
                -- Nothing here answers. The exchange is simply forgotten.
                exchange = nil :: any
            elseif target == "/hold" then
                -- Nothing here answers either, and the exchange lives on.
                table.insert(held, exchange)
            elseif target == "/error" then
                -- The handler fails before it has responded.
                pcall(function()
                    local method = exchange.method
                    exchange = nil :: any
                    error(method)
                end)
            elseif target == "/forget" then
                -- The response starts, and then nothing keeps its writer.
                exchange.respond(200).write("first")
                exchange = nil :: any
            elseif target == "/fail" then
                -- The handler fails after it has responded and tells nobody.
                pcall(function()
                    local writer = exchange.respond(200)
                    exchange = nil :: any
                    writer.write("partial")
                    error("no more")
                end)
            elseif target == "/dated" then
                local date = {name = "Date", value = "Thu, 01 Jan 1970 00:00:00 GMT"}
                exchange.respond(200, {date}).close()
            elseif target == "/pad" then
                padded += 1
                exchange.respond(200, {{name = "x-pad", value = string.rep("p", 4000)}}).close()
            elseif target == "/count" then
                local writer = exchange.respond(200)
                writer.write(tostring(padded))
                writer.close()
            elseif string.sub(target, 1, 7) == "/bytes/" then
                local writer = exchange.respond(200)
                local block = string.rep("y", 10000)
                local sent = true
                for _ = 1, tonumber(string.sub(target, 8)) :: number do
                    sent = writer.write(block)
                    if not sent then
                        break
                    end
                end
                writer.close()
                report(`{target} {sent}`)
            elseif string.sub(target, 1, 7) == "/lines/" then
                -- Many short writes, with no wait between them.
                local writer = exchange.respond(200)
                local line = string.rep("z", 29) .. "\n"
                for _ = 1, tonumber(string.sub(target, 8)) :: number do
                    if not writer.write(line) then
                        break
                    end
                end
                writer.close()
            elseif string.sub(target, 1, 6) == "/heap/" then
                -- A live heap of small tables, as an application cache is,
                -- large enough that a run of the collector over all of it
                -- costs this machine the given seconds of CPU. The collector
                -- marks a table in one step, so one table of them all would
                -- be one pause.
                local goal = tonumber(string.sub(target, 7)) :: number
                local clock = if cpu() > 0 then cpu else os.clock
                local cost = 0
                while cost < goal do
                    for bucket = #cache + 1, math.max(16, 2 * #cache) do
                        local items = {}
                        for index = 1, 3000 do
                            items[index] = {id = index, name = `item {bucket} {index}`, tags = {index, bucket}}
                        end
                        cache[bucket] = items
                    end
                    local before = clock()
                    collectgarbage("collect")
                    cost = clock() - before
                end
                local writer = exchange.respond(200)
                writer.write(tostring(cost))
                writer.close()
            elseif target == "/gauge" then
                -- The most CPU the thread used between two turns of a task
                -- that wakes every few milliseconds, until told to stop.
                gauging = true
                local worst = 0
                local last = cpu()
                while gauging do
                    scope.wait(0.003)
                    local now = cpu()
                    worst = math.max(worst, now - last)
                    last = now
                end
                local writer = exchange.respond(200)
                writer.write(tostring(worst))
                writer.close()
            elseif target == "/gauged" then
                gauging = false
                exchange.respond(200).close()
            elseif target == "/runs" then
                -- While this response stays open, the collector goes through
                -- the heap twice for it. Report how long the second time
                -- took, and whether a third came soon after.
                local writer = exchange.respond(200)
                writer.write("runs ")
                local seen = dropped()
                while seen[1] do
                    scope.wait(0.002)
                end
                local first = os.clock()
                seen = dropped()
                while seen[1] do
                    scope.wait(0.002)
                end
                local second = os.clock()
                seen = dropped()
                local length = second - first
                local stop = second + math.min(5 + 2 * length, 10 * length)
                local again = false
                repeat
                    scope.wait(0.01)
                    if os.clock() >= stop then
                        break
                    end
                    again = seen[1] == nil
                until again
                writer.write(`{length} {again}`)
                writer.close()
            elseif target == "/quiet" then
                -- The CPU the thread uses while this response stays open for
                -- ten seconds, and how often it goes back to sleep.
                local writer = exchange.respond(200)
                writer.write("cpu ")
                local before, slept = cpu(), sleeps()
                scope.wait(10)
                writer.write(`{cpu() - before} {sleeps() - slept}`)
                writer.close()
            elseif target == "/spoil" then
                -- Report the request as it arrived, then change every part
                -- of it that a script can change.
                local parts = {exchange.method, target, exchange.body}
                for index, header in exchange.headers do
                    table.insert(parts, `{index}:{header.name}={header.value}`)
                    header.name = "spoiled"
                    header.value = "spoiled"
                    header.extra = true
                end
                table.insert(exchange.headers, {name = "added", value = "added"})
                exchange.headers[1] = nil
                local writer = exchange.respond(200)
                writer.write(table.concat(parts, " "))
                writer.close()
            elseif target == "/apart" then
                -- Whether this request's tables are its own and open to
                -- changes, and whether changes to earlier ones have lasted.
                local rows = {exchange.headers, table.unpack(exchange.headers)} :: {any}
                local own = true
                for _, row in rows do
                    own = own and not table.isfrozen(row) and table.find(held, row) == nil
                end
                local lasting = true
                for _, row in held do
                    lasting = lasting and row.value == "changed"
                end
                local parts = {}
                for _, row in rows do
                    if row.name then
                        table.insert(parts, `{row.name}={row.value}`)
                    end
                    row.name = "changed"
                    row.value = "changed"
                    table.insert(held, row)
                end
                local writer = exchange.respond(200)
                writer.write(`{own} {lasting} {table.concat(parts, " ")}`)
                writer.close()
            elseif target == "/work" or target == "/toil" then
                -- The response is complete, and the task keeps the thread
                -- until the test lets go of it.
                exchange.respond(200).close()
                if target == "/toil" then
                    report("toiling")
                end
                busy()
            elseif target == "/spin" then
                -- Half a millisecond of work for each request, whatever the
                -- machine, and how many of them ran between two timers.
                spun += 1
                streak += 1
                longest = math.max(longest, streak)
                if spun == 1 then
                    scope.spawn(function()
                        while not relieved do
                            scope.wait(0.001)
                            streak = 0
                        end
                    end)
                elseif spun == 2000 then
                    report("spinning")
                end
                local stop = os.clock() + 0.0005
                while not relieved and os.clock() < stop do
                end
                exchange.respond(200).close()
            elseif target == "/relief" then
                relieved = true
                local writer = exchange.respond(200)
                writer.write(`{spun} {longest}`)
                writer.close()
            elseif target == "/idle" then
                -- An idle second, and then one that is all work.
                local before, slept = cpu(), sleeps()
                scope.wait(1)
                local used = cpu() - before
                slept = sleeps() - slept
                before = cpu()
                local stop = os.clock() + 1
                while os.clock() < stop do
                end
                local writer = exchange.respond(200)
                writer.write(`{used} {cpu() - before} {slept}`)
                writer.close()
            else
                local agent = ""
                for _, header in exchange.headers do
                    if header.name == "user-agent" then
                        agent = header.value
                    end
                end
                local writer = exchange.respond(200, {{name = "X-Agent", value = agent}})
                writer.write(`{exchange.method} {target} {#exchange.body}:{exchange.body}`)
                writer.close()
            end
        end)
    end
end)
"#;

struct Service {
    addr: SocketAddr,
    reports: mpsc::Receiver<String>,
    interrupt: InterruptHandle,
    /// Lets go of a handler that keeps the server's thread busy.
    release: mpsc::Sender<()>,
    thread: Option<thread::JoinHandle<Result<(), String>>>,
}

fn serve(limits: HttpLimits) -> Service {
    let (report, reports) = mpsc::channel::<String>();
    let interrupt = InterruptHandle::default();
    let stop = interrupt.clone();
    let (release, released) = mpsc::channel();
    let thread = thread::spawn(move || {
        run(report, released, stop, limits).map_err(|error| error.to_string())
    });
    let url = reports
        .recv_timeout(TIMEOUT)
        .expect("server reports its URL");
    let addr = url.strip_prefix("url http://").unwrap().parse().unwrap();
    Service {
        addr,
        reports,
        interrupt,
        release,
        thread: Some(thread),
    }
}

fn run(
    report: mpsc::Sender<String>,
    released: mpsc::Receiver<()>,
    stop: InterruptHandle,
    limits: HttpLimits,
) -> mlua::Result<()> {
    {
        let lua = Lua::new();
        stop.install_vm_hook(&lua);
        let ctx = fino::standard_context(&lua, stop.clone())?;
        fino::install_http_with_limits(&lua, &ctx, None, limits)?;
        let globals = lua.globals();
        globals.raw_set(
            "report",
            lua.create_function(move |_, line: String| {
                report.send(line).map_err(mlua::Error::external)
            })?,
        )?;
        globals.raw_set(
            "busy",
            lua.create_function(move |_, ()| {
                released
                    .recv_timeout(TIMEOUT)
                    .map_err(mlua::Error::external)
            })?,
        )?;
        globals.raw_set(
            "cpu",
            lua.create_function(|_, ()| Ok(cpu::ThreadClock::current().seconds()))?,
        )?;
        globals.raw_set(
            "sleeps",
            lua.create_function(|_, ()| Ok(cpu::thread_sleeps() as f64))?,
        )?;
        let script = fino::load_inline(&lua, InlineLanguage::Luau, ROUTES)?;
        match stop.run_until(Instant::now() + LIFETIME, || script.call::<()>(ctx)) {
            Err(error) if error.downcast_ref::<Interrupted>().is_some() => Ok(()),
            other => other,
        }
    }
}

impl Service {
    fn connect(&self) -> BufReader<TcpStream> {
        let socket = TcpStream::connect_timeout(&self.addr, TIMEOUT).unwrap();
        socket.set_read_timeout(Some(TIMEOUT)).unwrap();
        socket.set_nodelay(true).unwrap();
        BufReader::new(socket)
    }

    fn report(&self) -> String {
        self.reports.recv_timeout(TIMEOUT).expect("server report")
    }

    fn release(&self) {
        self.release.send(()).unwrap();
    }

    fn stop(mut self) {
        self.interrupt.request();
        self.thread.take().unwrap().join().unwrap().unwrap();
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.interrupt.request();
    }
}

#[derive(Debug)]
struct Reply {
    status: u16,
    head: String,
    body: Vec<u8>,
    /// How many chunks carried the body, when it was chunked.
    chunks: usize,
}

impl Reply {
    fn text(&self) -> &str {
        std::str::from_utf8(&self.body).unwrap()
    }

    fn field(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|line| {
            let (field, value) = line.split_once(':')?;
            field.eq_ignore_ascii_case(name).then_some(value.trim())
        })
    }
}

fn send(peer: &mut BufReader<TcpStream>, bytes: &[u8]) {
    peer.get_mut().write_all(bytes).unwrap();
}

/// Read one response, with its body delimited as HTTP/1.1 prescribes.
fn reply_to(peer: &mut BufReader<TcpStream>, method: &str) -> io::Result<Reply> {
    let mut head = String::new();
    loop {
        let mut line = String::new();
        if peer.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if line == "\r\n" {
            break;
        }
        head.push_str(&line);
    }
    let status = head[9..12].parse().unwrap();
    let mut reply = Reply {
        status,
        head,
        body: Vec::new(),
        chunks: 0,
    };
    if method == "HEAD" || matches!(status, 100 | 204 | 304) {
        return Ok(reply);
    }
    if let Some(length) = reply.field("content-length") {
        reply.body = vec![0; length.parse().unwrap()];
        peer.read_exact(&mut reply.body)?;
    } else if reply.field("transfer-encoding") == Some("chunked") {
        loop {
            let mut line = String::new();
            peer.read_line(&mut line)?;
            let size = usize::from_str_radix(line.trim(), 16).unwrap();
            let mut chunk = vec![0; size + 2];
            peer.read_exact(&mut chunk)?;
            assert_eq!(&chunk[size..], b"\r\n");
            if size == 0 {
                break;
            }
            reply.chunks += 1;
            reply.body.extend_from_slice(&chunk[..size]);
        }
    } else {
        peer.read_to_end(&mut reply.body)?;
    }
    Ok(reply)
}

fn reply(peer: &mut BufReader<TcpStream>) -> Reply {
    reply_to(peer, "GET").unwrap()
}

/// True once the server has closed the connection.
fn closed(peer: &mut BufReader<TcpStream>) -> bool {
    let mut rest = Vec::new();
    match peer.read_to_end(&mut rest) {
        Ok(_) => rest.is_empty(),
        Err(error) => error.kind() == io::ErrorKind::ConnectionReset,
    }
}

#[test]
fn a_connection_is_reused_for_sequential_and_pipelined_requests() {
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    for index in 0..3 {
        send(
            &mut peer,
            format!("GET /turn{index} HTTP/1.1\r\nHost: x\r\nUser-Agent: probe\r\n\r\n").as_bytes(),
        );
        let reply = reply(&mut peer);
        assert_eq!(reply.status, 200);
        assert_eq!(reply.text(), format!("GET /turn{index} 0:"));
        assert_eq!(reply.field("x-agent"), Some("probe"));
        assert_eq!(reply.field("content-length"), Some("13"));
        assert_eq!(reply.field("connection"), None, "{}", reply.head);
        assert!(
            reply
                .field("date")
                .is_some_and(|date| date.ends_with(" GMT"))
        );
    }

    // Three requests in one segment are answered in order. The middle one
    // has a body, and the response to the first is streamed.
    send(
        &mut peer,
        b"GET /stream HTTP/1.1\r\nHost: x\r\n\r\n\
          POST /body HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\n\r\nabcd\
          GET /last HTTP/1.1\r\nHost: x\r\n\r\n",
    );
    let streamed = reply(&mut peer);
    assert_eq!(streamed.field("transfer-encoding"), Some("chunked"));
    assert_eq!(streamed.text(), "firstsecond");
    assert_eq!(service.report(), "stream true");
    assert_eq!(reply(&mut peer).text(), "POST /body 4:abcd");
    assert_eq!(reply(&mut peer).text(), "GET /last 0:");

    // HEAD and 204 responses carry no body and keep the connection.
    send(&mut peer, b"HEAD /head HTTP/1.1\r\nHost: x\r\n\r\n");
    let head = reply_to(&mut peer, "HEAD").unwrap();
    assert_eq!((head.status, head.field("content-length")), (200, None));
    send(&mut peer, b"GET /empty HTTP/1.1\r\nHost: x\r\n\r\n");
    let empty = reply(&mut peer);
    assert_eq!((empty.status, empty.field("content-length")), (204, None));
    assert_eq!(empty.field("transfer-encoding"), None);

    // The peer ends the connection with `Connection: close`.
    send(
        &mut peer,
        b"GET /bye HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
    );
    let last = reply(&mut peer);
    assert_eq!(last.field("connection"), Some("close"));
    assert_eq!(last.text(), "GET /bye 0:");
    assert!(closed(&mut peer));
    service.stop();
}

#[test]
fn a_finished_response_leaves_before_its_handler_goes_on_working() {
    // Responses to requests that arrived together are sent together, but
    // the last of them does not wait for the script to come back to the loop.
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    let mut other = service.connect();
    // The handler keeps the thread until the release below, so this response
    // can only have left before it.
    send(&mut peer, b"GET /work HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(reply(&mut peer).status, 200);
    // A second request waits for the busy handler, and both of the next pair
    // are answered once the first of them has been.
    send(&mut peer, b"GET /work HTTP/1.1\r\nHost: x\r\n\r\n");
    send(&mut other, b"GET /second HTTP/1.1\r\nHost: x\r\n\r\n");
    service.release();
    service.release();
    assert_eq!(reply(&mut peer).status, 200);
    assert_eq!(reply(&mut other).text(), "GET /second 0:");
    service.stop();
}

/// Send each request on its own connection while the server's thread is busy,
/// so that they are all waiting when it next looks.
fn arrive_together(service: &Service, targets: &[&str]) -> Vec<BufReader<TcpStream>> {
    let mut busy = service.connect();
    send(&mut busy, b"GET /work HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(reply(&mut busy).status, 200);
    let peers = targets
        .iter()
        .map(|target| {
            let mut peer = service.connect();
            let request = format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n");
            send(&mut peer, request.as_bytes());
            peer
        })
        .collect();
    service.release();
    peers
}

#[test]
fn a_batch_is_answered_whatever_becomes_of_each_of_its_requests() {
    let service = serve(HttpLimits::default());
    let mut peers = arrive_together(
        &service,
        &["/one", "/error", "/hold", "/stream", "/fail", "/last"],
    );
    // The plain ones wait for none of the others. The held one is never
    // answered, so a batch that waited for all of them would not be either.
    for (index, body) in [(0, "GET /one 0:"), (5, "GET /last 0:")] {
        let reply = reply(&mut peers[index]);
        assert_eq!(reply.text(), body);
        assert!(reply.field("content-length").is_some(), "{}", reply.head);
    }
    let stream = reply(&mut peers[3]);
    assert_eq!((stream.text(), stream.chunks), ("firstsecond", 2));
    assert_eq!(service.report(), "stream true");
    // The failed handlers' exchanges end once the collector has been by.
    assert_eq!(reply(&mut peers[1]).status, 503);
    assert_eq!(reply(&mut peers[4]).text(), "partial");
    // The exchange that a handler still holds stays open.
    let pause = Duration::from_millis(100);
    peers[2].get_ref().set_read_timeout(Some(pause)).unwrap();
    let error = peers[2].read(&mut [0; 1]).unwrap_err();
    assert!(would_wait(&error), "{error}");
    service.stop();
}

fn would_wait(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

#[test]
fn clients_that_send_ahead_leave_time_for_others_and_for_timers() {
    // Every one of these requests is ready when the one before it has been
    // answered, so the script always has another to accept. They would keep
    // it for ten seconds, several hundred at a time.
    const REQUESTS: usize = 20_000;
    for peers in [1, 20] {
        let service = serve(HttpLimits::default());
        let mut ahead: Vec<_> = (0..peers)
            .map(|_| {
                let mut peer = service.connect();
                let mut sender = peer.get_ref().try_clone().unwrap();
                let count = REQUESTS / peers;
                let send = thread::spawn(move || {
                    let request = b"GET /spin HTTP/1.1\r\nHost: x\r\n\r\n";
                    sender.write_all(&request.repeat(count)).unwrap();
                });
                let read =
                    thread::spawn(move || (0..count).all(|_| reply(&mut peer).status == 200));
                (send, read)
            })
            .collect();
        assert_eq!(service.report(), "spinning");
        // Another client arrives, and is answered in between.
        let mut other = service.connect();
        send(&mut other, b"GET /relief HTTP/1.1\r\nHost: x\r\n\r\n");
        let relief = reply(&mut other);
        let (spun, longest) = relief.text().split_once(' ').unwrap();
        assert!(spun.parse::<usize>().unwrap() < REQUESTS, "{spun} requests");
        // Five milliseconds of them is ten.
        let longest: usize = longest.parse().unwrap();
        assert!(longest <= 50, "{longest} requests between two timers");
        // The clients that sent ahead lose nothing by it.
        for (send, read) in ahead.drain(..) {
            send.join().unwrap();
            assert!(read.join().unwrap());
        }
        service.stop();
    }
}

#[test]
fn a_listener_that_looks_for_requests_itself_leaves_time_for_others_and_for_timers() {
    // Each client has sent its next request before it gets an answer, so the
    // listener finds new requests whenever it has sent the responses.
    const REQUESTS: usize = 20_000;
    const PEERS: usize = 8;
    let service = serve(HttpLimits::default());
    let ahead: Vec<_> = (0..PEERS)
        .map(|_| {
            let mut peer = service.connect();
            let mut sender = peer.get_ref().try_clone().unwrap();
            let send = thread::spawn(move || {
                let request = b"GET /quick HTTP/1.1\r\nHost: x\r\n\r\n";
                sender.write_all(&request.repeat(REQUESTS)).unwrap();
            });
            let read = thread::spawn(move || (0..REQUESTS).all(|_| reply(&mut peer).status == 200));
            (send, read)
        })
        .collect();
    // Another client's task waits for timers, and says how many requests were
    // answered between two of them at most.
    let mut other = service.connect();
    send(&mut other, b"GET /timers HTTP/1.1\r\nHost: x\r\n\r\n");
    let longest: usize = reply(&mut other).text().parse().unwrap();
    // Five milliseconds of them is a thousand or so.
    assert!(longest <= REQUESTS * PEERS / 10, "{longest} requests");
    for (send, read) in ahead {
        send.join().unwrap();
        assert!(read.join().unwrap());
    }
    service.stop();
}

#[test]
fn an_accept_inside_a_spawn_leaves_the_task_that_spawned_it_alone() {
    // The nested `accept` finds no request, and the task below it is between
    // two calls that no wait separates. Its response has to stay whole, and
    // the tasks must not pile up on the stack while requests keep arriving.
    let service = serve(HttpLimits::default());
    let mut first = service.connect();
    send(&mut first, b"GET /respawn HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(reply(&mut first).status, 200);
    let clients: Vec<_> = (0..4)
        .map(|_| {
            let mut peers: Vec<_> = (0..16).map(|_| service.connect()).collect();
            thread::spawn(move || {
                for _ in 0..500 {
                    for peer in &mut peers {
                        send(peer, b"GET / HTTP/1.1\r\nHost: x\r\n\r\n");
                    }
                    for peer in &mut peers {
                        let reply = reply(peer);
                        assert_eq!(reply.field("content-length"), Some("5"));
                        assert_eq!(reply.text(), "whole");
                    }
                }
            })
        })
        .collect();
    for client in clients {
        client.join().unwrap();
    }
    service.stop();
}

#[test]
fn a_batch_that_passes_the_output_limit_is_sent_and_nobody_is_closed() {
    // Forty responses of 60 kB, held for one another, would come to more
    // than twice what the listener may hold. Each peer has sent its next
    // request too, which is taken up when the first response has gone,
    // whether or not the last request of the batch is answered.
    for last in ["/last", "/hold"] {
        let service = serve(HttpLimits::default().with_server_output_buffer(1 << 20));
        let both = "/bytes/6 HTTP/1.1\r\nHost: x\r\n\r\nGET /next";
        let mut targets = vec![both; 40];
        targets.push(last);
        let mut peers = arrive_together(&service, &targets);
        for peer in &mut peers[..40] {
            assert_eq!(reply(peer).body.len(), 60_000);
            assert_eq!(service.report(), "/bytes/6 true");
            assert_eq!(reply(peer).text(), "GET /next 0:");
        }
        service.stop();
    }
}

#[test]
fn a_response_keeps_its_length_when_its_task_finishes_another_first() {
    let service = serve(HttpLimits::default());
    let mut peers = arrive_together(&service, &["/pair", "/other"]);
    assert_eq!(reply(&mut peers[1]).text(), "other");
    let first = reply(&mut peers[0]);
    assert_eq!(first.field("content-length"), Some("7"), "{}", first.head);
    assert_eq!(first.text(), "one two");
    service.stop();
}

#[test]
fn a_finished_response_is_sent_before_its_listener_closes() {
    // Another request is waiting, so the response is held for its answer,
    // which never comes.
    let service = serve(HttpLimits::default());
    let mut peers = arrive_together(&service, &["/shutdown", "/other"]);
    assert_eq!(reply(&mut peers[0]).text(), "bye");
    assert_eq!(service.report(), "shut down");
    assert!(closed(&mut peers[1]));
    service.stop();
}

#[test]
fn a_connection_that_ends_in_the_middle_of_a_batch_makes_way_for_another() {
    let service = serve(HttpLimits::default().with_server_connections(8));
    let mut peers = arrive_together(
        &service,
        &["/toil", "/a", "/b", "/c", "/d", "/e", "/f", "/g"],
    );
    // The connection that kept the server busy has gone, and its place went
    // to the last of these. Two more wait for a place.
    let mut later: Vec<_> = (0..2)
        .map(|_| {
            let mut peer = service.connect();
            send(&mut peer, b"GET /later HTTP/1.1\r\nHost: x\r\n\r\n");
            peer
        })
        .collect();
    // The server works on the first of the batch, with the others queued.
    // Two of them reset their connections, which it finds out when it sends
    // the responses, and their places pass to the peers that wait.
    assert_eq!(service.report(), "toiling");
    for index in [4, 2] {
        let peer = peers.remove(index).into_inner();
        socket2::SockRef::from(&peer)
            .set_linger(Some(Duration::ZERO))
            .unwrap();
    }
    service.release();
    assert_eq!(reply(&mut peers[0]).status, 200);
    for (peer, target) in peers[1..].iter_mut().zip(["/a", "/c", "/e", "/f", "/g"]) {
        assert_eq!(reply(peer).text(), format!("GET {target} 0:"));
    }
    for peer in &mut later {
        assert_eq!(reply(peer).text(), "GET /later 0:");
    }
    service.stop();
}

#[test]
fn http_1_0_peers_close_unless_they_ask_to_keep_the_connection() {
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    send(&mut peer, b"GET /old HTTP/1.0\r\n\r\n");
    let reply_1_0 = reply(&mut peer);
    assert_eq!(reply_1_0.field("connection"), Some("close"));
    assert_eq!(reply_1_0.text(), "GET /old 0:");
    assert!(closed(&mut peer));

    // A streamed response to HTTP/1.0 cannot be chunked. It ends at EOF.
    let mut peer = service.connect();
    send(
        &mut peer,
        b"GET /stream HTTP/1.0\r\nConnection: keep-alive\r\n\r\n",
    );
    let streamed = reply(&mut peer);
    assert_eq!(streamed.field("transfer-encoding"), None);
    assert_eq!(streamed.text(), "firstsecond");

    let mut peer = service.connect();
    for _ in 0..2 {
        send(
            &mut peer,
            b"GET /kept HTTP/1.0\r\nConnection: keep-alive\r\n\r\n",
        );
        let kept = reply(&mut peer);
        assert_eq!(kept.field("connection"), Some("keep-alive"));
        assert_eq!(kept.text(), "GET /kept 0:");
    }
    service.stop();
}

#[test]
fn a_response_that_begins_after_its_listener_closed_is_refused() {
    let service = serve(HttpLimits::default().with_server_output_buffer(65_536));
    let mut peers = arrive_together(&service, &["/late", "/other"]);
    let report = service.report();
    assert!(
        report.starts_with("false") && report.contains("closed: HTTP peer disconnected"),
        "{report}"
    );
    for peer in &mut peers {
        assert!(closed(peer));
    }
    service.stop();
}

#[test]
fn hundreds_of_connections_are_served_at_once() {
    let service = serve(HttpLimits::default());
    let mut peers: Vec<_> = (0..400).map(|_| service.connect()).collect();
    for round in 0..2 {
        for (index, peer) in peers.iter_mut().enumerate() {
            send(
                peer,
                format!("GET /{round}/{index} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes(),
            );
        }
        for (index, peer) in peers.iter_mut().enumerate().rev() {
            assert_eq!(reply(peer).text(), format!("GET /{round}/{index} 0:"));
        }
    }
    service.stop();
}

#[test]
fn the_host_bounds_open_connections_and_later_peers_wait_their_turn() {
    let service = serve(HttpLimits::default().with_server_connections(2));
    let mut first = service.connect();
    let mut second = service.connect();
    let mut third = service.connect();
    for peer in [&mut first, &mut second, &mut third] {
        send(peer, b"GET /bounded HTTP/1.1\r\nHost: x\r\n\r\n");
    }
    assert_eq!(reply(&mut first).status, 200);
    assert_eq!(reply(&mut second).status, 200);
    // The third peer is connected to the backlog and has not been read.
    third
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    let waiting = reply_to(&mut third, "GET").unwrap_err();
    assert!(
        matches!(
            waiting.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        ),
        "{waiting}"
    );
    drop(first);
    third.get_ref().set_read_timeout(Some(TIMEOUT)).unwrap();
    assert_eq!(reply(&mut third).text(), "GET /bounded 0:");
    service.stop();
}

#[test]
fn a_slow_peer_is_served_without_delaying_others() {
    let service = serve(HttpLimits::default());
    let mut slow = service.connect();
    let request = b"POST /slow HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n\
                    3\r\nabc\r\n2;ext=1\r\nde\r\n0\r\nX-Trailer: 1\r\n\r\n";
    for byte in request.chunks(1) {
        send(&mut slow, byte);
        if byte == b"\n" {
            // Another peer completes a request between this one's lines.
            let mut other = service.connect();
            send(&mut other, b"GET /other HTTP/1.1\r\nHost: x\r\n\r\n");
            assert_eq!(reply(&mut other).text(), "GET /other 0:");
        }
    }
    assert_eq!(reply(&mut slow).text(), "POST /slow 5:abcde");

    // A peer that has not started reading holds a 4 MiB response back. The
    // handler's write waits for it while other requests are served.
    send(&mut slow, b"GET /large HTTP/1.1\r\nHost: x\r\n\r\n");
    let mut other = service.connect();
    for _ in 0..20 {
        send(&mut other, b"GET /other HTTP/1.1\r\nHost: x\r\n\r\n");
        assert_eq!(reply(&mut other).text(), "GET /other 0:");
    }
    let large = reply(&mut slow);
    assert_eq!(large.body.len(), 4 * 1024 * 1024);
    assert!(
        large
            .body
            .chunks(16)
            .all(|chunk| chunk == b"0123456789abcdef")
    );
    assert_eq!(service.report(), "large true");
    service.stop();
}

#[test]
fn a_peer_that_disconnects_mid_request_or_mid_response_is_dropped() {
    let service = serve(HttpLimits::default());
    // Part of a head, then part of a body.
    let mut partial = service.connect();
    send(&mut partial, b"GET /never HTTP/1.1\r\nHos");
    drop(partial);
    let mut partial = service.connect();
    send(
        &mut partial,
        b"POST /never HTTP/1.1\r\nHost: x\r\nContent-Length: 100\r\n\r\npartial",
    );
    drop(partial);

    // The handler finds out when it writes to a peer that left.
    let mut leaver = service.connect();
    send(&mut leaver, b"GET /stream HTTP/1.1\r\nHost: x\r\n\r\n");
    let mut first = [0; 5];
    leaver.read_exact(&mut first).unwrap();
    drop(leaver);
    assert_eq!(service.report(), "stream false");

    let mut peer = service.connect();
    send(&mut peer, b"GET /after HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(reply(&mut peer).text(), "GET /after 0:");
    service.stop();
}

#[test]
fn requests_the_listener_cannot_accept_get_an_error_status_and_a_close() {
    let service = serve(HttpLimits::default());
    let cases: [(&[u8], u16); 6] = [
        (b"NOT HTTP\r\n\r\n", 400),
        (
            b"POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n",
            400,
        ),
        (
            b"POST / HTTP/1.1\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n",
            400,
        ),
        (
            b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\nxyz\r\n",
            400,
        ),
        (b"POST / HTTP/1.1\r\nContent-Length: 1048577\r\n\r\n", 413),
        (
            b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n100001\r\n",
            413,
        ),
    ];
    for (request, status) in cases {
        let mut peer = service.connect();
        send(&mut peer, request);
        let rejected = reply(&mut peer);
        assert_eq!(rejected.status, status, "{}", rejected.head);
        assert_eq!(rejected.field("connection"), Some("close"));
        assert!(closed(&mut peer));
    }

    let mut peer = service.connect();
    send(&mut peer, b"GET / HTTP/1.1\r\n");
    let field = format!("X-Fill: {}\r\n", "a".repeat(4000));
    for _ in 0..110 {
        if peer.get_mut().write_all(field.as_bytes()).is_err() {
            break;
        }
    }
    assert_eq!(reply(&mut peer).status, 431);

    // A body of exactly the limit is accepted after `100 Continue`.
    let mut peer = service.connect();
    send(
        &mut peer,
        b"POST /full HTTP/1.1\r\nHost: x\r\nExpect: 100-continue\r\nContent-Length: 1048576\r\n\r\n",
    );
    assert_eq!(reply(&mut peer).status, 100);
    send(&mut peer, &vec![b'z'; 1024 * 1024]);
    let full = reply(&mut peer);
    assert_eq!(full.body.len(), "POST /full 1048576:".len() + 1024 * 1024);

    // A handler that drops its exchange leaves the peer with a 503.
    let mut peer = service.connect();
    send(&mut peer, b"GET /abandon HTTP/1.1\r\nHost: x\r\n\r\n");
    let abandoned = reply(&mut peer);
    assert_eq!(abandoned.status, 503);
    assert!(closed(&mut peer));
    service.stop();
}

#[test]
fn closing_the_scope_closes_idle_and_active_connections() {
    let service = serve(HttpLimits::default());
    let mut idle: Vec<_> = (0..50).map(|_| service.connect()).collect();
    for peer in idle.iter_mut().take(25) {
        send(peer, b"GET /warm HTTP/1.1\r\nHost: x\r\n\r\n");
        assert_eq!(reply(peer).status, 200);
    }
    let mut active = service.connect();
    send(&mut active, b"GET /stream HTTP/1.1\r\nHost: x\r\n\r\n");
    let mut first = [0; 5];
    active.read_exact(&mut first).unwrap();
    let mut canceller = service.connect();
    send(&mut canceller, b"GET /cancel HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(service.report(), "cancelling");

    let mut service = service;
    service.thread.take().unwrap().join().unwrap().unwrap();
    let addr = &service.addr;
    for peer in idle.iter_mut().chain([&mut active, &mut canceller]) {
        let mut rest = Vec::new();
        match peer.read_to_end(&mut rest) {
            Ok(_) => {}
            Err(error) => assert_eq!(error.kind(), io::ErrorKind::ConnectionReset),
        }
    }
    // Windows tries a refused loopback connection again for about two seconds.
    assert_eq!(
        TcpStream::connect(addr).unwrap_err().kind(),
        io::ErrorKind::ConnectionRefused
    );
}

#[cfg(target_os = "linux")]
#[test]
fn an_idle_server_with_open_connections_uses_no_cpu() {
    let service = serve(HttpLimits::default());
    let mut idle: Vec<_> = (0..100).map(|_| service.connect()).collect();
    for peer in &mut idle {
        send(peer, b"GET /warm HTTP/1.1\r\nHost: x\r\n\r\n");
        assert_eq!(reply(peer).status, 200);
    }
    // The handler reports what its thread did across a one-second wait, with
    // a hundred keep-alive connections open and the accept loop parked.
    let mut peer = service.connect();
    send(&mut peer, b"GET /idle HTTP/1.1\r\nHost: x\r\n\r\n");
    let idle = numbers(reply(&mut peer).text());
    let [used, worked, slept] = idle[..] else {
        panic!("{idle:?}");
    };
    // A loop that never blocks would use as much of the machine as the busy
    // second did. One that looks every 50 ms would sleep twenty times.
    assert!(
        used <= worked / 4.0 && slept <= 10.0,
        "an idle second used {used} s of CPU in {slept} turns, a busy one {worked} s"
    );
    service.stop();
}

/// The numbers in a handler's report.
fn numbers(text: &str) -> Vec<f64> {
    text.split_whitespace()
        .filter_map(|word| word.parse().ok())
        .collect()
}

#[test]
fn closed_listeners_and_ended_scopes_release_their_place() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_http(&lua, &ctx)?;
    // The provider grants a bounded number of listeners at a time.
    fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local http = require("@fino/http")
local task = require("@fino/task")
local ctx = ...
task.scope(ctx, function(scope)
    for _ = 1, 100 do
        http.listen(ctx, scope).close()
    end
end)
for _ = 1, 100 do
    task.scope(ctx, function(scope)
        http.listen(ctx, scope)
    end)
end
"#,
    )?
    .call::<()>(ctx)
}

#[test]
fn a_peer_that_never_reads_holds_one_response_and_delays_nobody() {
    // The flooder's connection lasts this long after it stops taking
    // responses. Peers that had to wait for it would wait as long.
    let timeout = Duration::from_secs(5);
    let service = serve(HttpLimits::default().with_server_write_timeout(timeout));
    let flooder = TcpStream::connect(service.addr).unwrap();
    flooder.set_nonblocking(true).unwrap();
    let batch = b"GET /pad HTTP/1.1\r\nHost: x\r\n\r\n".repeat(1000);
    let started = Instant::now();
    let mut refused = None;
    let mut slowest = Duration::ZERO;
    // Pipeline requests as fast as the socket takes them and read nothing.
    while started.elapsed() < Duration::from_secs(2) && refused.is_none() {
        for _ in 0..50 {
            match (&flooder).write(&batch) {
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => {
                    refused = Some(error);
                    break;
                }
            }
        }
        // Meanwhile another peer is answered promptly.
        let asked = Instant::now();
        let mut peer = service.connect();
        send(&mut peer, b"GET /fair HTTP/1.1\r\nHost: x\r\n\r\n");
        assert_eq!(reply(&mut peer).text(), "GET /fair 0:");
        slowest = slowest.max(asked.elapsed());
        // The system keeps the port of a closed connection for a while, and
        // macOS has 16,384. Without this pause a fast machine uses them all
        // up here and leaves none for the tests that run at the same time.
        thread::sleep(Duration::from_millis(1));
    }
    assert!(slowest < timeout, "a peer waited {slowest:?}");

    // The listener stopped taking the flooder's requests once a response
    // could not be sent, so it answered no more than the sockets hold.
    let mut peer = service.connect();
    send(&mut peer, b"GET /count HTTP/1.1\r\nHost: x\r\n\r\n");
    let answered: usize = reply(&mut peer).text().parse().unwrap();
    assert!(answered < 20_000, "{answered} responses were produced");

    // A peer that takes nothing for the write timeout is closed.
    let deadline = Instant::now() + TIMEOUT;
    while refused.is_none() && Instant::now() < deadline {
        match (&flooder).write(&batch) {
            Err(error) if error.kind() != io::ErrorKind::WouldBlock => refused = Some(error),
            _ => thread::sleep(Duration::from_millis(20)),
        }
    }
    assert!(refused.is_some(), "the peer that never read stayed open");
    service.stop();
}

#[test]
fn a_peer_that_stops_reading_a_closing_response_is_closed() {
    let timeout = Duration::from_millis(500);
    let service = serve(HttpLimits::default().with_server_write_timeout(timeout));
    let mut peer = service.connect();
    send(
        &mut peer,
        b"GET /large HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
    );
    // The handler finds out when its write fails.
    assert_eq!(service.report(), "large false");
    let mut received = Vec::new();
    let _ = peer.read_to_end(&mut received);
    assert!(received.len() < 4 * 1024 * 1024, "{} bytes", received.len());
    service.stop();
}

/// Ask for `blocks` blocks of 10,000 bytes and take `rate` bytes a second
/// in steady small reads. Returns the body bytes received and the time taken.
fn trickle(addr: SocketAddr, blocks: usize, rate: usize) -> (usize, Duration) {
    let step = Duration::from_millis(50);
    // The socket keeps the buffers the system gives any client.
    let mut peer = TcpStream::connect(addr).unwrap();
    peer.set_read_timeout(Some(TIMEOUT)).unwrap();
    let request = format!("GET /bytes/{blocks} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    peer.write_all(request.as_bytes()).unwrap();
    let started = Instant::now();
    let mut buffer = vec![0; rate / 20];
    let mut body = 0;
    loop {
        match peer.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            // Chunk sizes are hexadecimal, so they never contain the filler.
            Ok(count) => body += buffer[..count].iter().filter(|&&byte| byte == b'y').count(),
        }
        thread::sleep(step);
    }
    (body, started.elapsed())
}

// Progress between the socket's own reports is read from the system's send
// queue, which this measures on Linux only. A peer's system makes room known
// a step at a time, on loopback 100 to 200 kB with the buffers a client gets
// by default, and a reader slower than a step each write timeout looks like
// one that reads nothing. These readers are several times faster than that.
#[cfg(target_os = "linux")]
#[test]
fn readers_that_take_data_within_each_write_timeout_finish_and_one_that_takes_nothing_is_closed() {
    let timeout = Duration::from_secs(1);
    let service = serve(HttpLimits::default().with_server_write_timeout(timeout));
    let addr = service.addr;
    // Each response is large enough to stay unsent for several write
    // timeouts at its reader's pace.
    let readers: Vec<_> = [(200, 400_000), (440, 1_000_000), (840, 2_000_000)]
        .into_iter()
        .map(|(blocks, rate)| {
            (
                blocks,
                rate,
                thread::spawn(move || trickle(addr, blocks, rate)),
            )
        })
        .collect();

    // Meanwhile a peer asks for as much and reads none of it.
    let mut stalled = service.connect();
    send(&mut stalled, b"GET /bytes/841 HTTP/1.1\r\nHost: x\r\n\r\n");

    for (blocks, rate, reader) in readers {
        let (body, took) = reader.join().unwrap();
        assert_eq!(body, blocks * 10_000, "at {rate} bytes a second");
        assert!(took > timeout * 3, "{rate} bytes a second took {took:?}");
    }
    let mut received = Vec::new();
    let _ = stalled.read_to_end(&mut received);
    assert!(received.len() < 8_410_000, "{} bytes", received.len());
    // Each handler saw its writes through, except the stalled peer's.
    let mut reports: Vec<_> = (0..4).map(|_| service.report()).collect();
    reports.sort();
    assert_eq!(
        reports,
        [
            "/bytes/200 true",
            "/bytes/440 true",
            "/bytes/840 true",
            "/bytes/841 false"
        ]
    );
    service.stop();
}

// The system goes on sending for a moment after the listener's last write,
// into room the peer already had. Linux says when it last sent anything.
#[cfg(target_os = "linux")]
#[test]
fn a_peer_that_takes_nothing_is_closed_after_one_write_timeout() {
    // Long enough that a busy machine does not add most of another.
    let timeout = Duration::from_secs(4);
    let service = serve(HttpLimits::default().with_server_write_timeout(timeout));
    let mut stalled = service.connect();
    let asked = Instant::now();
    send(&mut stalled, b"GET /bytes/221 HTTP/1.1\r\nHost: x\r\n\r\n");
    // The handler's write fails when the listener closes the connection.
    assert_eq!(service.report(), "/bytes/221 false");
    let waited = asked.elapsed();
    assert!(
        waited >= timeout && waited < timeout * 7 / 4,
        "closed after {waited:?}"
    );
    service.stop();
}

#[test]
fn a_peer_that_goes_away_with_a_response_unsent_frees_its_place_at_once() {
    let service = serve(HttpLimits::default().with_server_connections(1));
    let mut first = service.connect();
    send(&mut first, b"GET /bytes/45 HTTP/1.1\r\nHost: x\r\n\r\n");
    // The handler is done, and part of its response still waits for a peer
    // that then goes away without reading.
    assert_eq!(service.report(), "/bytes/45 true");
    drop(first);
    // The one connection the listener keeps is free again long before the
    // write timeout would have closed it, which this peer does not wait for.
    let mut second = service.connect();
    send(&mut second, b"GET /next HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(reply(&mut second).text(), "GET /next 0:");
    service.stop();
}

#[test]
fn the_wait_for_the_next_request_starts_when_the_response_has_gone() {
    let timeout = Duration::from_secs(1);
    let service = serve(
        HttpLimits::default()
            .with_server_read_timeout(timeout)
            .with_server_idle_timeout(timeout)
            .with_server_write_timeout(LIFETIME),
    );
    let mut buffer = vec![0; 64 * 1024];
    let mut read = |peer: &mut BufReader<TcpStream>, body: &mut usize| {
        let count = peer.read(&mut buffer).unwrap_or(0);
        // Chunk sizes are hexadecimal, so they never contain the filler.
        *body += buffer[..count].iter().filter(|&&byte| byte == b'y').count();
        count
    };
    // Each response is more than the system's buffers hold, so its handler
    // ends once the peer has read a part. The system takes the rest in large
    // steps, and sizes spread over a step leave the listener some of one.
    let mut peers = Vec::new();
    for blocks in (1200..1360).step_by(20) {
        let mut peer = service.connect();
        let request = format!("GET /bytes/{blocks} HTTP/1.1\r\nHost: x\r\n\r\n");
        send(&mut peer, request.as_bytes());
        let mut body = 0;
        let ended = loop {
            assert_ne!(read(&mut peer, &mut body), 0, "ended before its handler");
            if let Ok(report) = service.reports.try_recv() {
                break report;
            }
            thread::sleep(Duration::from_millis(2));
        };
        assert_eq!(ended, format!("/bytes/{blocks} true"));
        peers.push((peer, body, blocks * 10_000));
    }
    // The peers now take nothing for several idle and read timeouts.
    thread::sleep(timeout * 3);
    for (mut peer, mut body, sent) in peers {
        // The connection idles out after the rest, which ends the last read.
        while read(&mut peer, &mut body) > 0 {}
        assert_eq!(body, sent);
    }
    service.stop();
}

#[test]
fn limits_too_long_for_the_clock_mean_no_limit() {
    let service = serve(
        HttpLimits::default()
            .with_server_read_timeout(Duration::MAX)
            .with_server_idle_timeout(Duration::MAX)
            .with_server_write_timeout(Duration::MAX),
    );
    let mut peer = service.connect();
    for _ in 0..2 {
        send(
            &mut peer,
            b"POST /forever HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\nok",
        );
        assert_eq!(reply(&mut peer).text(), "POST /forever 2:ok");
    }
    // A response larger than the socket takes at once waits on the peer.
    send(&mut peer, b"GET /large HTTP/1.1\r\nHost: x\r\n\r\n");
    thread::sleep(Duration::from_millis(100));
    assert_eq!(reply(&mut peer).body.len(), 4 * 1024 * 1024);
    service.stop();
}

#[test]
fn short_writes_share_chunks() {
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    send(&mut peer, b"GET /lines/100000 HTTP/1.1\r\nHost: x\r\n\r\n");
    let lines = reply(&mut peer);
    assert_eq!(lines.body.len(), 3_000_000);
    assert!(
        lines
            .body
            .chunks(30)
            .all(|line| line == [&[b'z'; 29][..], b"\n"].concat())
    );
    assert!(lines.chunks < 1000, "{} chunks", lines.chunks);
    service.stop();
}

#[test]
fn peers_that_take_nothing_are_closed_for_room_and_delay_nobody() {
    let service = serve(HttpLimits::default().with_server_output_buffer(1 << 20));
    // Peers ask for 20 MB and read none of it, until the listener holds as
    // much as it may and closes one of them. How many that takes depends on
    // the system: macOS takes over a megabyte for a peer, in steps, and each
    // step makes room for the others. The peer closed is one whose handler
    // saw its write fail. No write timeout has passed, so nothing else
    // closed it.
    let mut stalled = Vec::new();
    let mut shed = 0;
    while shed == 0 {
        assert!(stalled.len() < 128, "no peer was closed for room");
        let mut peer = service.connect();
        send(&mut peer, b"GET /bytes/2001 HTTP/1.1\r\nHost: x\r\n\r\n");
        stalled.push(peer);
        match service.reports.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                assert_eq!(line, "/bytes/2001 false");
                shed += 1;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(error) => panic!("{error}"),
        }
    }

    // A peer that reads is answered at once, whatever the size, and does not
    // wait for the write timeout that would close the others in a minute.
    let mut small = service.connect();
    send(&mut small, b"GET /fair HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(reply(&mut small).text(), "GET /fair 0:");
    let mut large = service.connect();
    send(&mut large, b"GET /bytes/100 HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(reply(&mut large).body.len(), 1_000_000);

    // What else was closed meanwhile was one of the peers that take nothing.
    loop {
        match service.report().as_str() {
            "/bytes/2001 false" => shed += 1,
            "/bytes/100 true" => break,
            other => panic!("{other}"),
        }
    }
    assert!(shed < stalled.len(), "every peer that waited was closed");
    drop(stalled);
    service.stop();
}

#[test]
fn slow_readers_share_the_room_and_all_finish() {
    // Twelve peers that each fall a quarter of a megabyte behind would
    // need more than the listener may hold.
    let service = serve(HttpLimits::default().with_server_output_buffer(2 << 20));
    let addr = service.addr;
    let readers: Vec<_> = (0..12)
        .map(|_| thread::spawn(move || trickle(addr, 150, 500_000)))
        .collect();
    // Meanwhile nobody else waits for them.
    let mut peer = service.connect();
    let mut slowest = Duration::ZERO;
    while !readers.iter().all(|reader| reader.is_finished()) {
        let asked = Instant::now();
        send(&mut peer, b"GET /fair HTTP/1.1\r\nHost: x\r\n\r\n");
        assert_eq!(reply(&mut peer).text(), "GET /fair 0:");
        slowest = slowest.max(asked.elapsed());
        thread::sleep(Duration::from_millis(20));
    }
    for reader in readers {
        let (body, took) = reader.join().unwrap();
        assert_eq!(body, 1_500_000, "after {took:?}");
        assert_eq!(service.report(), "/bytes/150 true");
        // A peer that waited for the readers would wait until most of what
        // they asked for had gone.
        assert!(slowest < took / 2, "a peer waited {slowest:?} of {took:?}");
    }
    service.stop();
}

#[test]
fn the_head_the_body_and_an_idle_connection_each_have_their_own_time() {
    let (read, idle) = (Duration::from_secs(2), Duration::from_secs(3));
    let service = serve(
        HttpLimits::default()
            .with_server_read_timeout(read)
            .with_server_idle_timeout(idle),
    );
    // Each part arrives well within its own time.
    let pause = read * 5 / 8;

    // A head that never completes is closed without an answer. The clocks
    // here start before the listener's can, so no wait measures too short.
    let started = Instant::now();
    let mut peer = service.connect();
    send(&mut peer, b"GET /slow HTTP/1.1\r\nHost: x\r\n");
    assert!(closed(&mut peer));
    let waited = started.elapsed();
    assert!(waited >= read, "{waited:?}");

    // The head and the body together may take longer than either limit.
    let mut peer = service.connect();
    send(&mut peer, b"POST /split HTTP/1.1\r\nHost: x\r\n");
    thread::sleep(pause);
    send(&mut peer, b"Content-Length: 4\r\n\r\nab");
    thread::sleep(pause);
    let started = Instant::now();
    send(&mut peer, b"cd");
    assert_eq!(reply(&mut peer).text(), "POST /split 4:abcd");

    // Between requests the connection has the idle time.
    assert!(closed(&mut peer));
    let waited = started.elapsed();
    assert!(waited >= idle, "{waited:?}");

    // A body that stops arriving is answered, and the connection goes
    // away once the peer has had a moment to read the answer.
    let mut peer = service.connect();
    send(
        &mut peer,
        b"POST /stall HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\n\r\nab",
    );
    let late = reply(&mut peer);
    assert_eq!(late.status, 408);
    assert_eq!(late.field("connection"), Some("close"));
    assert!(closed(&mut peer));
    service.stop();
}

/// What a run of the collector over the large heap of the next two tests
/// takes: seconds of CPU.
const RUN: &str = "GET /heap/0.2 HTTP/1.1\r\nHost: x\r\n\r\n";

#[test]
fn a_dropped_exchange_is_found_on_a_large_heap_without_a_pause() {
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    send(&mut peer, RUN.as_bytes());
    let run: f64 = reply(&mut peer).text().parse().unwrap();

    // Watch the thread's longest turn while an exchange is dropped.
    let mut gauge = service.connect();
    send(&mut gauge, b"GET /gauge HTTP/1.1\r\nHost: x\r\n\r\n");
    let mut dropped = service.connect();
    send(&mut dropped, b"GET /abandon HTTP/1.1\r\nHost: x\r\n\r\n");
    let dropped = thread::spawn(move || reply(&mut dropped).status);
    // Other requests are served all the while.
    while !dropped.is_finished() {
        send(&mut peer, b"GET /meanwhile HTTP/1.1\r\nHost: x\r\n\r\n");
        assert_eq!(reply(&mut peer).status, 200);
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(dropped.join().unwrap(), 503);
    send(&mut peer, b"GET /gauged HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(reply(&mut peer).status, 200);
    // Collecting the whole heap at once would be one turn.
    let worst: f64 = reply(&mut gauge).text().parse().unwrap();
    assert!(
        worst <= run / 4.0,
        "one turn used {worst} s of CPU, a run of the collector {run} s"
    );
    service.stop();
}

#[test]
fn an_open_response_on_a_large_heap_costs_a_run_of_the_collector_ever_more_rarely() {
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    send(&mut peer, RUN.as_bytes());
    assert_eq!(reply(&mut peer).status, 200);
    // A stream held open may have been dropped, so the collector goes twice
    // through the heap for it. It then rests for eight times as long as that
    // took. The handler watches a part of that time, in which a collector
    // that did not rest would have been through the heap again.
    send(&mut peer, b"GET /runs HTTP/1.1\r\nHost: x\r\n\r\n");
    let runs = reply(&mut peer);
    let runs = runs.text().strip_prefix("runs ").unwrap();
    assert!(runs.ends_with("false"), "a run of {runs}");
    service.stop();
}

#[test]
fn a_response_that_its_handler_holds_stays_open_and_writable() {
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    let asked = Instant::now();
    send(&mut peer, b"GET /quiet HTTP/1.1\r\nHost: x\r\n\r\n");
    // The handler writes again after ten idle seconds, and then closes.
    let quiet = reply(&mut peer);
    let waited = asked.elapsed();
    assert!(waited >= Duration::from_secs(10), "ended after {waited:?}");
    // The collector runs for it three times in ten seconds, for a few slices.
    // All the while would be thousands of slices, with a sleep between each,
    // and a loop that never sleeps would use most of the ten seconds.
    let quiet = numbers(quiet.text());
    let [used, slept] = quiet[..] else {
        panic!("{quiet:?}");
    };
    assert!(
        used <= 1.0 && slept <= 200.0,
        "an idle response cost {used} s of CPU in {slept} turns"
    );
    service.stop();
}

#[test]
fn a_response_whose_writer_is_dropped_ends_without_help_from_the_script() {
    let service = serve(HttpLimits::default());
    for (target, body) in [("/forget", "first"), ("/fail", "partial")] {
        let mut peer = service.connect();
        send(
            &mut peer,
            format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes(),
        );
        // The server then sits idle, and the body still ends.
        assert_eq!(reply(&mut peer).text(), body);
    }
    service.stop();
}

#[test]
fn a_dropped_exchange_is_answered_without_help_from_the_script() {
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    // The handler forgets the exchange and the server then sits idle.
    send(&mut peer, b"GET /abandon HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(reply(&mut peer).status, 503);
    service.stop();
}

#[test]
fn a_peer_that_ends_its_side_after_a_request_is_answered_and_closed() {
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    send(&mut peer, b"GET /last HTTP/1.1\r\nHost: x\r\n\r\n");
    peer.get_ref().shutdown(Shutdown::Write).unwrap();
    assert_eq!(reply(&mut peer).text(), "GET /last 0:");
    // The end of the peer's input is seen at once, not at the idle timeout.
    assert!(closed(&mut peer));
    service.stop();
}

#[test]
fn a_handler_date_replaces_the_listener_date() {
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    send(&mut peer, b"GET /dated HTTP/1.1\r\nHost: x\r\n\r\n");
    let dated = reply(&mut peer);
    let dates: Vec<&str> = dated
        .head
        .lines()
        .filter(|line| line.to_ascii_lowercase().starts_with("date:"))
        .collect();
    assert_eq!(
        dates,
        ["date: Thu, 01 Jan 1970 00:00:00 GMT"],
        "{}",
        dated.head
    );
    send(&mut peer, b"GET /plain HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(
        reply(&mut peer)
            .field("date")
            .is_some_and(|date| date.ends_with("GMT"))
    );
    service.stop();
}

#[test]
fn a_dropped_writer_is_found_while_requests_keep_arriving() {
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    // The collector starts by itself once the heap has doubled. That takes
    // more requests than arrive here, so it is the listener that runs it.
    send(&mut peer, b"GET /heap/0.1 HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(reply(&mut peer).status, 200);
    let mut dropped = service.connect();
    send(&mut dropped, b"GET /forget HTTP/1.1\r\nHost: x\r\n\r\n");
    let ended = thread::spawn(move || reply(&mut dropped).text().to_owned());
    while !ended.is_finished() {
        send(&mut peer, b"GET /fair HTTP/1.1\r\nHost: x\r\n\r\n");
        assert_eq!(reply(&mut peer).text(), "GET /fair 0:");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(ended.join().unwrap(), "first");
    service.stop();
}

#[test]
fn chunk_framing_and_request_targets_are_held_to_the_strict_forms() {
    let service = serve(HttpLimits::default());
    let chunked = "POST /c HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n";
    let long = format!("GET /{} HTTP/1.1\r\nHost: x\r\n\r\n", "a".repeat(70_000));
    let longer = format!("GET /{} HTTP/1.1\r\nHost: x\r\n\r\n", "a".repeat(400_000));
    let cases: [(String, u16); 9] = [
        (format!("{chunked}3\r\nabc\r\n0\r\n\r\n"), 200),
        (format!("{chunked}3 ;note=1\r\nabc\r\n0\r\n\r\n"), 200),
        // A line feed without its carriage return.
        (format!("{chunked}3\nabc\r\n0\r\n\r\n"), 400),
        (format!("{chunked}3\r\nabc\n0\r\n\r\n"), 400),
        (format!("{chunked}3\r\nabc\r\n0\n\n"), 400),
        // A carriage return that does not end the line.
        (format!("{chunked}3\r\r\nabc\r\n0\r\n\r\n"), 400),
        (long, 414),
        (longer, 414),
        ("GET /a`b HTTP/1.1\r\nHost: x\r\n\r\n".to_owned(), 400),
    ];
    for (request, status) in cases {
        let mut peer = service.connect();
        // The listener may answer and close before a long request is sent.
        let _ = peer.get_mut().write_all(request.as_bytes());
        let reply = reply(&mut peer);
        let shown = &request[..request.len().min(80)];
        assert_eq!(reply.status, status, "{shown:?}");
        if status == 200 {
            assert_eq!(reply.text(), "POST /c 3:abc", "{shown:?}");
        } else {
            assert_eq!(reply.field("connection"), Some("close"), "{shown:?}");
        }
    }
    service.stop();
}

#[test]
fn a_head_that_repeats_gives_every_exchange_its_own_tables() {
    // The listener keeps a template of a head that arrives again. Each
    // exchange still gets tables of its own, whatever a handler did to the
    // ones before, and a different head is not mistaken for a known one.
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    let mut other = service.connect();
    let plain = "GET /spoil HTTP/1.1\r\nHost: x\r\nX-Trace: abc\r\nAccept: */*\r\n\r\n";
    let seen = "GET /spoil  1:host=x 2:x-trace=abc 3:accept=*/*";
    for round in 0..6 {
        let peer = if round % 2 == 0 {
            &mut peer
        } else {
            &mut other
        };
        send(peer, plain.as_bytes());
        assert_eq!(reply(peer).text(), seen, "round {round}");
    }
    // The same length and the same bytes at the start, middle and end.
    let near = plain.replace("X-Trace: abc", "X-Trace: abd");
    send(&mut peer, near.as_bytes());
    assert_eq!(
        reply(&mut peer).text(),
        "GET /spoil  1:host=x 2:x-trace=abd 3:accept=*/*"
    );
    // A body is not part of the head, and names keep their own order.
    let posted = "POST /spoil HTTP/1.1\r\nAccept: */*\r\nHost: x\r\nContent-Length: 2\r\n\r\n";
    for body in ["ab", "cd", "ef"] {
        send(&mut other, format!("{posted}{body}").as_bytes());
        assert_eq!(
            reply(&mut other).text(),
            format!("POST /spoil {body} 1:accept=*/* 2:host=x 3:content-length=2")
        );
    }
    // A head too long for a template, three times over.
    let long = format!(
        "GET /spoil HTTP/1.1\r\nHost: x\r\nX-Pad: {}\r\n\r\n",
        "p".repeat(2000)
    );
    for _ in 0..3 {
        send(&mut peer, long.as_bytes());
        let text = reply(&mut peer).text().to_owned();
        assert!(
            text.starts_with("GET /spoil  1:host=x 2:x-pad=ppp"),
            "{text}"
        );
        assert_eq!(text.len(), "GET /spoil  1:host=x 2:x-pad=".len() + 2000);
    }
    // More heads than the listener keeps templates for, each sent often
    // enough to have one, and then the first again.
    for round in 0..3 {
        for index in 0..40 {
            let head = format!("GET /spoil HTTP/1.1\r\nHost: x\r\nX-N: {index:04}\r\n\r\n");
            send(&mut peer, head.as_bytes());
            assert_eq!(
                reply(&mut peer).text(),
                format!("GET /spoil  1:host=x 2:x-n={index:04}"),
                "round {round}"
            );
        }
    }
    send(&mut peer, plain.as_bytes());
    assert_eq!(reply(&mut peer).text(), seen);
    service.stop();
}

#[test]
fn a_script_can_change_and_keep_the_tables_of_a_head_that_repeats() {
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    for round in 0..8 {
        send(
            &mut peer,
            b"GET /apart HTTP/1.1\r\nHost: x\r\nX-Trace: abc\r\n\r\n",
        );
        assert_eq!(
            reply(&mut peer).text(),
            "true true host=x x-trace=abc",
            "round {round}"
        );
    }
    service.stop();
}

#[test]
fn heads_that_share_a_template_slot_are_kept_apart() {
    // The listener keeps sixteen templates, so of seventeen heads two share
    // a slot. Every pair takes turns, with each head once alone, twice
    // running and often enough to have a template when the other comes.
    let service = serve(HttpLimits::default());
    let mut peer = service.connect();
    for left in 0..17 {
        for right in 0..left {
            for turn in [0, 1, 0, 1, 1, 0, 0, 0, 1, 0, 1, 1, 1, 0, 1] {
                let index = [left, right][turn];
                let head = format!("GET /spoil HTTP/1.1\r\nHost: x\r\nX-N: {index:04}\r\n\r\n");
                send(&mut peer, head.as_bytes());
                assert_eq!(
                    reply(&mut peer).text(),
                    format!("GET /spoil  1:host=x 2:x-n={index:04}"),
                );
            }
        }
    }
    service.stop();
}

#[test]
fn the_fast_path_and_the_polling_protocol_give_a_script_the_same_tables() -> mlua::Result<()> {
    let (report, reports) = mpsc::channel::<String>();
    let client = thread::spawn(move || {
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let url: String = reports.recv_timeout(TIMEOUT).unwrap();
            let addr: SocketAddr = url.strip_prefix("http://").unwrap().parse().unwrap();
            let mut peer = BufReader::new(TcpStream::connect(addr).unwrap());
            peer.get_ref().set_read_timeout(Some(TIMEOUT)).unwrap();
            send(
                &mut peer,
                b"POST /shape?q=1 HTTP/1.1\r\nHost: x\r\nX-One: 1\r\n\r\n",
            );
            shapes.push(reply(&mut peer).text().to_owned());
        }
        shapes
    });
    let lua = Lua::new();
    let stop = InterruptHandle::default();
    stop.install_vm_hook(&lua);
    let ctx = fino::standard_context(&lua, stop.clone())?;
    fino::install_http(&lua, &ctx)?;
    lua.globals().raw_set(
        "report",
        lua.create_function(move |_, line: String| {
            report.send(line).map_err(mlua::Error::external)
        })?,
    )?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local http = require("@fino/http")
local task = require("@fino/task")
local ctx = ...

-- The same provider without its fast path, as a wrapping host presents it.
local polling = table.clone(ctx)
polling.http = table.clone(ctx.http)
polling.http.listen = function(owner, port)
    local listener = ctx.http.listen(owner, port)
    return {url = listener.url, close = listener.close, poll_accept = listener.poll_accept}
end

local function shape(value: any): string
    local parts = {}
    for key, field in value do
        local shown = type(field)
        if shown == "string" then
            shown = field
        elseif shown == "table" then
            shown = `\{{shape(field)}\}`
        end
        table.insert(parts, `{key}={shown}`)
    end
    table.sort(parts)
    return `{if table.isfrozen(value) then "frozen" else "open"} {table.concat(parts, ",")}`
end

task.scope(ctx, function(scope)
    for _, host in {ctx, polling} do
        local server = http.listen(host, scope)
        report(server.url)
        local exchange = server.accept()
        local before = shape(exchange)
        local writer = exchange.respond(200)
        local again = pcall(exchange.respond, 200)
        writer.write(`{before} | {shape(writer)} | {shape(exchange)} | {again}`)
        writer.close()
        server.close()
    end
end)
"#,
    )?;
    // A client that fails sends nothing, and the script would wait forever.
    // The deadline ends that wait.
    let served = stop.run_until(Instant::now() + 2 * TIMEOUT, || script.call::<()>(ctx));
    let Ok(shapes) = client.join() else {
        panic!("the client failed, and the script gave {served:?}");
    };
    served?;
    assert_eq!(shapes[0], shapes[1]);
    let exchange = "frozen body=,headers={open 1={open name=host,value=x},2={open name=x-one,value=1}},method=POST,respond=function,target=/shape?q=1";
    assert_eq!(
        shapes[0],
        format!("{exchange} | frozen close=function,write=function | {exchange} | false")
    );
    Ok(())
}
