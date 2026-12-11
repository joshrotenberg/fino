use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use super::*;

struct Request {
    line: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

fn request(listener: &TcpListener) -> io::Result<(BufReader<TcpStream>, Request)> {
    let socket = accept(listener)?;
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(Duration::from_secs(4)))?;
    socket.set_write_timeout(Some(Duration::from_secs(4)))?;
    let mut client = BufReader::new(socket);
    let mut line = String::new();
    client.read_line(&mut line)?;
    let mut headers = BTreeMap::new();
    loop {
        let mut field = String::new();
        if client.read_line(&mut field)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if field == "\r\n" {
            break;
        }
        let (name, value) = field.split_once(':').expect("HTTP header");
        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
    }
    let size = headers
        .get("content-length")
        .map_or(0, |value| value.parse().expect("HTTP body length"));
    let mut body = vec![0; size];
    client.read_exact(&mut body)?;
    Ok((
        client,
        Request {
            line,
            headers,
            body,
        },
    ))
}

fn reply(client: &mut BufReader<TcpStream>, head: &str, body: &[u8]) -> io::Result<()> {
    write!(
        client.get_mut(),
        "HTTP/1.1 {head}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )?;
    client.get_mut().write_all(body)
}

fn expect_closed(client: &mut BufReader<TcpStream>) {
    match client.read(&mut [0; 1]) {
        Ok(0) => {}
        Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
        result => panic!("intermediate HTTP connection is still open: {result:?}"),
    }
}

fn auth(request: &Request) {
    assert_eq!(request.headers["authorization"], "Bearer loopback-fixture");
    assert_eq!(request.headers["x-trace"], "preserved");
}

fn peer(listener: TcpListener, foreign: SocketAddr, cancel_hop: &AtomicBool) -> io::Result<()> {
    let authority = listener.local_addr()?.to_string();
    let (mut client, first) = request(&listener)?;
    assert_eq!(first.line, "GET /default HTTP/1.1\r\n");
    reply(&mut client, "302 Found\r\nLocation: /unexpected", b"first")?;
    drop(client);

    let (mut client, missing) = request(&listener)?;
    assert_eq!(missing.line, "GET /no-location HTTP/1.1\r\n");
    reply(&mut client, "302 Found", b"missing")?;
    drop(client);

    let (mut client, first) = request(&listener)?;
    assert_eq!(first.line, "POST /group/start HTTP/1.1\r\n");
    assert_eq!(first.headers["content-type"], "application/octet-stream");
    assert_eq!(first.body, b"body\0\xff");
    auth(&first);
    // The peer uses a body with no terminating chunk to prove the redirect does not wait for EOF.
    client.get_mut().write_all(
        b"HTTP/1.1 307 Temporary Redirect\r\nLocation: ?retained\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nx\r\n",
    )?;
    expect_closed(&mut client);
    drop(client);

    let (mut client, repeated) = request(&listener)?;
    assert_eq!(repeated.line, "POST /group/start?retained HTTP/1.1\r\n");
    assert_eq!(repeated.body, first.body);
    assert_eq!(repeated.headers["content-type"], "application/octet-stream");
    assert_eq!(repeated.headers["host"], authority);
    auth(&repeated);
    reply(
        &mut client,
        "303 See Other\r\nLocation: ../final?x=%20#fragment",
        b"",
    )?;
    drop(client);

    let (mut client, final_request) = request(&listener)?;
    assert_eq!(final_request.line, "GET /final?x=%20 HTTP/1.1\r\n");
    assert!(final_request.body.is_empty());
    assert!(!final_request.headers.contains_key("content-type"));
    assert_eq!(final_request.headers["host"], authority);
    auth(&final_request);
    reply(&mut client, "200 OK", b"final\0\xff")?;
    drop(client);

    for _ in 0..2 {
        let (mut client, next) = request(&listener)?;
        assert_eq!(next.line, "GET /loop HTTP/1.1\r\n");
        reply(&mut client, "302 Found\r\nLocation: /loop", b"")?;
    }

    let (mut client, next) = request(&listener)?;
    assert_eq!(next.line, "GET /cross HTTP/1.1\r\n");
    auth(&next);
    reply(
        &mut client,
        &format!("302 Found\r\nLocation: http://{foreign}/secret"),
        b"",
    )?;
    drop(client);

    for (path, cancelled) in [("/slow", false), ("/cancel", true)] {
        let (mut client, next) = request(&listener)?;
        assert_eq!(next.line, format!("GET {path}-start HTTP/1.1\r\n"));
        reply(&mut client, &format!("302 Found\r\nLocation: {path}"), b"")?;
        drop(client);
        let (mut client, slow) = request(&listener)?;
        assert_eq!(slow.line, format!("GET {path} HTTP/1.1\r\n"));
        if cancelled {
            cancel_hop.store(true, Ordering::Release);
        }
        expect_closed(&mut client);
    }

    let (mut client, next) = request(&listener)?;
    assert_eq!(next.line, "GET /recover HTTP/1.1\r\n");
    reply(&mut client, "200 OK", b"recovered")
}

#[test]
fn redirects_keep_transport_and_deadline_scope_and_close_intermediate_sockets() -> mlua::Result<()>
{
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let url = format!("http://{}", listener.local_addr()?);
    let foreign = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    foreign.set_nonblocking(true)?;
    let foreign_address = foreign.local_addr()?;
    let cancel_hop = Arc::new(AtomicBool::new(false));
    let observed = Arc::clone(&cancel_hop);
    let server = thread::spawn(move || peer(listener, foreign_address, &observed));

    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_http(&lua, &ctx)?;
    lua.globals().raw_set(
        "reached_cancel_hop",
        lua.create_function(move |_, ()| Ok(cancel_hop.load(Ordering::Acquire)))?,
    )?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local http = require("@fino/http")
local task = require("@fino/task")
local ctx, url = ...

local function readAll(response)
    local chunks = {}
    while true do
        local chunk = response.read(3)
        if chunk == nil then return table.concat(chunks) end
        table.insert(chunks, chunk)
    end
end

local headers = {
    {name = "authorization", value = "Bearer loopback-fixture"},
    {name = "x-trace", value = "preserved"},
}
local post = table.clone(headers)
table.insert(post, {name = "content-type", value = "application/octet-stream"})
task.with_timeout(ctx, 4, function()
    assert(task.scope(ctx, function(scope)
        local first = http.request(ctx, scope, url .. "/default")
        assert(first.status == 302 and readAll(first) == "first")
        local missing = http.request(ctx, scope, url .. "/no-location", {max_redirects = 1})
        assert(missing.status == 302 and readAll(missing) == "missing")
        local final = http.request(ctx, scope, url .. "/group/start", {
            max_redirects = 2, method = "POST", headers = post, body = "body\0\255",
        })
        assert(final.status == 200 and readAll(final) == "final\0\255")
        for _, test in {
            {"loop", "redirect limit exceeded"},
            {"cross", "redirect crosses the request origin"},
        } do
            local ok, failure = pcall(http.request, ctx, scope, url .. "/" .. test[1], {
                max_redirects = 1, headers = headers,
            })
            assert(not ok and string.find(tostring(failure), "redirect: " .. test[2], 1, true), tostring(failure))
        end
    end) == "completed")
end)

local ok, failure = pcall(task.with_timeout, ctx, 0.5, function()
    task.scope(ctx, function(scope)
        http.request(ctx, scope, url .. "/slow-start", {max_redirects = 1})
    end)
end)
assert(not ok and string.find(tostring(failure), "evaluation deadline exceeded", 1, true), tostring(failure))
task.with_timeout(ctx, 4, function()
    assert(task.scope(ctx, function(scope)
        scope.spawn(function()
            while not reached_cancel_hop() do
                scope.wait(0.005)
            end
            scope.cancel()
        end)
        http.request(ctx, scope, url .. "/cancel-start", {max_redirects = 1})
        error("cancelled redirect resumed")
    end) == "cancelled")
end)
assert(task.scope(ctx, function(scope)
    assert(readAll(http.request(ctx, scope, url .. "/recover")) == "recovered")
end) == "completed")
"#,
    )?;
    let result = script.call::<()>((ctx, url));
    let peer = server.join();
    result?;
    peer.unwrap()?;
    assert_eq!(
        foreign.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    Ok(())
}
