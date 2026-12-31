use std::process::Output;

use super::*;

fn run(script: &str, args: &[&str]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fetch.luau");
    std::fs::write(&path, format!("--!strict\n-- fino: script\n{script}")).unwrap();
    let cli = env!("CARGO_BIN_EXE_fino");
    let checked = Command::new(cli).arg("check").arg(&path).output().unwrap();
    assert!(checked.status.success(), "{checked:?}");
    Command::new(cli).arg(&path).args(args).output().unwrap()
}

pub(super) fn passes(script: &str) {
    let output = run(script, &[]);
    assert!(output.status.success(), "{output:?}");
}

pub(super) const PRELUDE: &str = r#"
local host = require("@fino/host")
local http = require("@fino/http")
local task = require("@fino/task")
local ctx = host.arguments(...)

local function has(text: unknown, part: string)
    assert(string.find(tostring(text), part, 1, true) ~= nil, tostring(text))
end
-- Not every test uses both.
local _ = {has, task}
"#;

#[test]
fn fetch_returns_status_headers_and_body_inside_a_scope() {
    passes(&format!(
        r#"{PRELUDE}
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    scope.spawn(function()
        while true do
            local exchange = server.accept()
            local sent = ""
            for _, header in exchange.headers do
                if header.name == "x-sent" then sent = header.value end
            end
            local status = tonumber(string.match(exchange.target, "%d+")) or 200
            local writer = exchange.respond(status, {{{{name = "X-Seen", value = `{{exchange.method}} {{sent}}`}}}})
            writer.write(exchange.body)
            writer.close()
        end
    end)

    local bytes = string.rep("\0\255\r\n", 30000)
    local reply: http.FetchResult = http.fetch(ctx, server.url .. "/200", {{
        method = "PUT", headers = {{{{name = "X-Sent", value = "yes"}}}}, body = bytes, timeout = 60, max_bytes = #bytes,
    }})
    assert(reply.status == 200 and reply.body == bytes)
    local seen = ""
    for _, header in reply.headers do
        if header.name == "x-seen" then seen = header.value end
    end
    assert(seen == "PUT yes", seen)
    assert(table.isfrozen(reply))

    -- An error status is a result, and so is a redirect.
    for _, status in {{404, 500, 302, 204}} do
        reply = http.fetch(ctx, `{{server.url}}/{{status}}`)
        assert(reply.status == status and reply.body == "")
    end

    -- One byte less is an error and not a shorter body.
    local ok, problem = pcall(function() return http.fetch(ctx, server.url, {{method = "POST", body = bytes, max_bytes = #bytes - 1}}) end)
    assert(not ok)
    has(problem, `@fino/http: too_large: the response body is larger than {{#bytes - 1}} bytes`)
    scope.cancel()
end)
"#
    ));
}

#[test]
fn fetch_accepts_16_mib_without_an_option_and_refuses_one_byte_more() {
    passes(&format!(
        r#"{PRELUDE}
local LIMIT = 16 * 1024 * 1024
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    scope.spawn(function()
        for _, extra in {{"", "x"}} do
            local writer = server.accept().respond(200)
            writer.write(string.rep("a", LIMIT))
            writer.write(extra)
            writer.close()
        end
    end)
    assert(#http.fetch(ctx, server.url).body == LIMIT)
    local ok, problem = pcall(function() return http.fetch(ctx, server.url) end)
    assert(not ok)
    has(problem, "larger than 16777216 bytes")
end)
"#
    ));
}

#[test]
fn fetch_releases_its_connection_on_every_path() {
    // Fino allows 32 requests and listeners at once, so each loop fails at
    // its end if a request before it was not released.
    passes(&format!(
        r#"{PRELUDE}
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    local served = 0
    scope.spawn(function()
        while true do
            local exchange = server.accept()
            served += 1
            scope.spawn(function()
                local writer = exchange.respond(200)
                writer.write(string.rep("x", 100000))
                if exchange.target == "/ends" then
                    writer.close()
                else
                    scope.wait(600)
                    writer.close()
                end
            end)
        end
    end)

    for _ = 1, 40 do
        local ok, problem = pcall(function() return http.fetch(ctx, server.url .. "/hangs", {{timeout = 0.02}}) end)
        assert(not ok)
        has(problem, "@fino/http: timeout: the response was not complete in 0.02 s")
    end
    for _ = 1, 40 do
        local ok, problem = pcall(function() return http.fetch(ctx, server.url .. "/hangs", {{max_bytes = 10}}) end)
        assert(not ok)
        has(problem, "larger than 10 bytes")
    end
    for _ = 1, 40 do
        local before = served
        local pending = scope.spawn(function()
            http.fetch(ctx, server.url .. "/hangs", {{timeout = 600}})
            error("the peer never ends this response")
        end)
        while served == before do scope.wait(0.001) end
        assert(pending.cancel())
    end
    for _ = 1, 40 do
        assert(#http.fetch(ctx, server.url .. "/ends", {{timeout = 600}}).body == 100000)
    end
    scope.cancel()
end)

-- No timer of a finished or cancelled request keeps a scope open.
local start = os.clock()
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    scope.spawn(function() server.accept().respond(204).close() end)
    http.fetch(ctx, server.url, {{timeout = 600}})
    local pending = scope.spawn(function() http.fetch(ctx, server.url, {{timeout = 600}}) end)
    scope.wait(0.02)
    assert(pending.cancel())
end)
assert(os.clock() - start < 300)
"#
    ));
}

#[test]
fn fetch_lets_the_other_tasks_of_its_scope_run() {
    passes(&format!(
        r#"{PRELUDE}
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    local finished = 0
    -- Neither request is answered before both have arrived.
    for index = 1, 2 do
        scope.spawn(function()
            assert(http.fetch(ctx, server.url, {{timeout = 60}}).status == 200)
            finished += 1
        end)
    end
    local first, second = server.accept(), server.accept()
    first.respond(200).close()
    second.respond(200).close()
    while finished < 2 do scope.wait(0.001) end
end)
"#
    ));
}

#[test]
fn fetch_rejects_wrong_options_before_it_connects() {
    passes(&format!(
        r#"{PRELUDE}
local fetch: any = http.fetch
for _, case: {{any}} in {{
    {{{{timeout = 0}}, "invalid: timeout must be a finite number of seconds greater than 0"}},
    {{{{timeout = math.huge}}, "invalid: timeout must be"}},
    {{{{timeout = 0 / 0}}, "invalid: timeout must be"}},
    {{{{timeout = "1"}}, "invalid: timeout must be"}},
    {{{{max_bytes = -1}}, "invalid: max_bytes must be a whole number, zero or greater"}},
    {{{{max_bytes = 1.5}}, "invalid: max_bytes must be"}},
    {{{{max_bytes = math.huge}}, "invalid: max_bytes must be"}},
    {{{{timeout_ms = 1}}, "invalid: unknown request option"}},
    {{{{max_redirects = 11}}, "invalid: max_redirects must be"}},
    {{"GET", "invalid: request options must be a table"}},
}} do
    local ok, problem = pcall(fetch, ctx, "http://127.0.0.1:1/", case[1])
    assert(not ok)
    has(problem, "@fino/http: " .. case[2])
end
local options: any = table.freeze({{timeout = 5, max_bytes = 5}})
local ok, problem = pcall(function() return http.fetch(ctx, "ftp://127.0.0.1/", options) end)
assert(not ok and options.timeout == 5)
has(problem, "expected an absolute HTTP or HTTPS URL")
"#
    ));
}

/// Answers one request with an unfinished body and reports whether the client
/// closed the connection before the script ended.
fn holding_peer() -> (String, JoinHandle<io::Result<()>>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let peer = thread::spawn(move || {
        let socket = accept(&listener)?;
        socket.set_nonblocking(false)?;
        socket.set_read_timeout(Some(Duration::from_secs(20)))?;
        let mut client = BufReader::new(socket);
        let mut line = String::new();
        while line != "\r\n" {
            line.clear();
            if client.read_line(&mut line)? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
        client
            .get_mut()
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nfirst")?;
        match client.read(&mut [0; 1]) {
            Ok(0) => {}
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
            result => panic!("the client did not close: {result:?}"),
        }
        // The script does not end before this connection is accepted.
        accept(&listener).map(drop)
    });
    (url, peer)
}

#[test]
fn an_outer_deadline_and_the_timeout_both_close_the_connection() {
    // Each fetch raises its own error, and the script then waits until the
    // peer has seen the end of the connection.
    for (body, expected) in [
        (
            "http.fetch(ctx, url, {timeout = 0.2})",
            "the response was not complete in 0.2 s",
        ),
        (
            "task.with_timeout(ctx, 0.2, function() http.fetch(ctx, url, {timeout = 60}) end)",
            "evaluation deadline exceeded",
        ),
        (
            "task.with_timeout(ctx, 60, function() http.fetch(ctx, url, {timeout = 0.2}) end)",
            "the response was not complete in 0.2 s",
        ),
        (
            "task.scope(ctx, function(scope)
                task.with_timeout(ctx, 0.2, function() http.fetch(ctx, url) end)
            end)",
            "evaluation deadline exceeded",
        ),
        (
            "task.with_timeout(ctx, 0.2, function()
                task.scope(ctx, function(scope) http.fetch(ctx, url) end)
            end)",
            "evaluation deadline exceeded",
        ),
    ] {
        let (url, peer) = holding_peer();
        let output = run(
            &format!(
                r#"{PRELUDE}
local tcp = require("@fino/tcp")
local _, argv = host.arguments(...)
local url = argv[1]
local ok, problem = pcall(function()
    {body}
end)
assert(not ok)
has(problem, "{expected}")
task.scope(ctx, function(scope)
    local port = assert(tonumber(string.match(url, "%d+$")))
    assert(tcp.connect(ctx, scope, "127.0.0.1", port).read() == nil)
end)
"#
            ),
            &[&url],
        );
        assert!(output.status.success(), "{body}: {output:?}");
        peer.join().unwrap().unwrap();
    }
}
