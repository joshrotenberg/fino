use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener},
    thread,
    time::Duration,
};

use super::fetch::{PRELUDE, passes};

/// Fino allows 32 requests and listeners at once, so a loop of 40 fails at its
/// end if the requests before it were not released.
#[test]
fn a_cancelled_request_releases_its_connection() {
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
                if exchange.target == "/silent" then
                    return
                end
                -- The client can be gone already.
                pcall(function()
                    local writer = exchange.respond(200)
                    writer.write(string.rep("x", if exchange.target == "/large" then 400000 else 10))
                    writer.close()
                end)
            end)
        end
    end)

    for _, path in {{"/small", "/large", "/silent"}} do
        for _ = 1, 40 do
            local request = scope.spawn(function()
                http.request(ctx, scope, server.url .. path)
                error("this request was cancelled")
            end)
            assert(request.cancel())
        end
    end
    assert(http.fetch(ctx, server.url .. "/large").status == 200)
    scope.cancel()
end)
"#
    ));
}

/// The peer answers from a thread of its own while the script keeps its thread
/// busy, so the head and the start of the body are there when the task that
/// waits for them is cancelled.
#[test]
fn a_cancelled_request_releases_its_connection_when_a_large_body_has_arrived() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    thread::spawn(move || {
        for socket in listener.incoming() {
            let mut socket = socket.unwrap();
            thread::spawn(move || {
                let _ = socket.read(&mut [0; 1024]);
                // Lets the task begin to wait.
                thread::sleep(Duration::from_millis(5));
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 400000\r\n\r\n");
                let _ = socket.write_all(&[b'x'; 400_000]);
            });
        }
    });
    passes(&format!(
        r#"{PRELUDE}
task.scope(ctx, function(scope)
    for _ = 1, 40 do
        local response: http.Response? = nil
        local request = scope.spawn(function()
            response = http.request(ctx, scope, "{url}")
        end)
        local started = os.clock()
        while os.clock() - started < 0.02 do end
        if not request.cancel() then
            -- On a busy machine, the answer can be there before the task waits.
            assert(response).close()
        end
    end
    assert(#http.fetch(ctx, "{url}").body == 400000)
end)
"#
    ));
}

#[test]
fn a_response_outlives_the_task_that_was_reading_it() {
    passes(&format!(
        r#"{PRELUDE}
task.scope(ctx, function(scope)
    local server = http.listen(ctx, scope)
    local go_on = task.channel(scope)
    scope.spawn(function()
        local writer = server.accept().respond(200)
        writer.write("first ")
        go_on.next()
        writer.write("second")
        writer.close()
    end)

    local response = http.request(ctx, scope, server.url)
    local text = ""
    local reader = scope.spawn(function()
        while true do
            text ..= assert(response.read())
        end
    end)
    while text == "" do scope.wait(0.001) end
    assert(reader.cancel())
    go_on.send(true)
    for chunk in response.read do text ..= chunk end
    assert(text == "first second", text)
    scope.cancel()
end)
"#
    ));
}

#[test]
fn a_cancelled_websocket_releases_its_connection() {
    passes(&format!(
        r#"{PRELUDE}
local tcp = require("@fino/tcp")
-- Without the limit, a connection that is not released can end in a hang.
task.with_timeout(ctx, 60, function() task.scope(ctx, function(scope)
    -- This peer never answers the handshake.
    local silent = tcp.listen(ctx, scope)
    local silent_url = `ws://127.0.0.1:{{silent.address.port}}/`
    for index = 1, 40 do
        local request = scope.spawn(function()
            http.websocket(ctx, scope, silent_url)
            error("this connection was cancelled")
        end)
        if index % 2 == 0 then
            silent.accept()
        end
        assert(request.cancel())
    end

    -- This one answers from a thread of its own while the script keeps its
    -- thread busy.
    local server = http.listen_websocket(ctx, scope)
    scope.spawn(function()
        while true do server.accept() end
    end)
    for _ = 1, 40 do
        local socket: http.WebSocket? = nil
        local request = scope.spawn(function()
            socket = http.websocket(ctx, scope, server.url)
        end)
        local started = os.clock()
        while os.clock() - started < 0.005 do end
        if not request.cancel() then
            -- On a busy machine, the answer can be there before the task waits.
            assert(socket).close()
        end
        scope.wait(0)
    end

    local socket = http.websocket(ctx, scope, server.url)
    socket.send("still works")
    socket.close()
    scope.cancel()
end) end)
"#
    ));
}
