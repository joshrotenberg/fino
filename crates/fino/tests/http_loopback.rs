use std::{
    cell::RefCell,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    thread::{self, JoinHandle},
    time::Duration,
};

use fino::{
    Entry, HttpError, InlineLanguage, InterruptHandle,
    mlua::{self, Lua},
};

#[path = "http_loopback/fetch.rs"]
mod fetch;
#[path = "support/loopback.rs"]
mod loopback;
#[path = "http_loopback/peer.rs"]
mod peer_fixture;
#[path = "http_loopback/redirects.rs"]
mod redirects;
#[path = "support/refused.rs"]
mod refused;
#[path = "http_loopback/request.rs"]
mod request;
#[path = "http_loopback/sse.rs"]
mod sse;
#[path = "http_loopback/tls.rs"]
mod tls;

use peer_fixture::accept;

/// `print` in a file run writes CRLF on Windows, like Luau's native print
/// (#213). Compare against LF there. `-i` and `-e` runs write LF everywhere,
/// so compare their output exactly. The output need not be UTF-8.
fn lf(stdout: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(stdout.len());
    for &byte in stdout {
        if cfg!(windows) && byte == b'\n' && output.last() == Some(&b'\r') {
            output.pop();
        }
        output.push(byte);
    }
    output
}

const TRANSCRIPT: &str = concat!(
    "loopback streamed typed binary data\n",
    "deadline settled\n",
    "scope cancellation settled\n",
    "follow-up response completed\n",
);

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/http-loopback.luau")
}

fn peer() -> io::Result<(String, JoinHandle<io::Result<()>>)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let url = format!("http://{}", listener.local_addr()?);
    let handle = thread::spawn(move || {
        for path in ["/deadline", "/cancel", "/?next=1"] {
            let socket = accept(&listener)?;
            socket.set_nonblocking(false)?;
            socket.set_read_timeout(Some(Duration::from_secs(4)))?;
            socket.set_write_timeout(Some(Duration::from_secs(4)))?;
            let mut client = BufReader::new(socket);
            let mut line = String::new();
            client.read_line(&mut line)?;
            assert_eq!(line, format!("GET {path} HTTP/1.1\r\n"));
            loop {
                line.clear();
                if client.read_line(&mut line)? == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                if line == "\r\n" {
                    break;
                }
            }
            if path == "/?next=1" {
                client.get_mut().write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnext",
                )?;
            } else {
                client.get_mut().write_all(
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nfirst\r\n",
                )?;
                // The peer deliberately holds its response open. Only the
                // scope-owned client can close this socket before the next GET.
                match client.read(&mut [0; 1]) {
                    Ok(0) => {}
                    Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
                    result => panic!("client did not close {path}: {result:?}"),
                }
            }
        }
        Ok(())
    });
    Ok((url, handle))
}

#[test]
fn cli_streams_and_closes_expired_and_cancelled_http_connections() -> io::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let fixture = fixture();
    let checked = Command::new(cli).arg("check").arg(&fixture).output()?;
    assert!(checked.status.success(), "{checked:?}");
    let (url, worker) = peer()?;
    let output = Command::new(cli).arg(fixture).arg(url).output()?;
    let disconnected = worker.join();
    assert!(output.status.success(), "{output:?}");
    disconnected.unwrap()?;
    assert_eq!(lf(&output.stdout), TRANSCRIPT.as_bytes());
    Ok(())
}

#[tokio::test(flavor = "current_thread")]
async fn embedded_http_runs_the_same_fixture_and_releases_each_cancelled_connection()
-> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    assert!(ctx.raw_get::<mlua::Value>("http")?.is_nil());
    fino::install_http(&lua, &ctx)?;
    let Entry::Script(script) = fino::load_entry(&lua, &fixture())? else {
        panic!("expected a loopback HTTP script");
    };
    let transcript = Rc::new(RefCell::new(String::new()));
    let lines = transcript.clone();
    lua.globals().raw_set(
        "print",
        lua.create_function(move |_, line: String| {
            let mut lines = lines.borrow_mut();
            lines.push_str(&line);
            lines.push('\n');
            Ok(())
        })?,
    )?;
    let (url, worker) = peer()?;
    let result = script.call::<()>((ctx, lua.create_sequence_from([url])?));
    let disconnected = worker.join();
    result?;
    disconnected.unwrap()?;
    assert_eq!(transcript.borrow().as_str(), TRANSCRIPT);
    Ok(())
}

#[test]
fn malformed_http_arguments_raise_an_error_before_the_request_starts() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_http(&lua, &ctx)?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local http = require("@fino/http")
local task = require("@fino/task")
local ctx, url, options = ...
return task.scope(ctx, function(scope)
    http.request(ctx, scope, url, options)
end)
"#,
    )?;
    let header = lua.create_table_from([("name", "transfer-encoding"), ("value", "chunked")])?;
    let options = lua.create_table_from([("headers", lua.create_sequence_from([header])?)])?;
    let redirects = lua.create_table_from([("max_redirects", 11)])?;
    let fractional = lua.create_table_from([("max_redirects", 1.5)])?;
    let negative = lua.create_table_from([("max_redirects", -1)])?;
    let string = lua.create_table_from([("max_redirects", "1")])?;
    let opt_in = lua.create_table_from([("max_redirects", 1)])?;
    for (url, options) in [
        ("ftp://127.0.0.1", None),
        ("https://user@127.0.0.1", None),
        ("http://localhost:0", None),
        ("http://127.0.0.1:1/", Some(options)),
        ("http://127.0.0.1:1/", Some(redirects)),
        ("http://127.0.0.1:1/", Some(fractional)),
        ("http://127.0.0.1:1/", Some(negative)),
        ("http://127.0.0.1:1/", Some(string)),
        ("http://127.0.0.1:1/bad%escape", Some(opt_in)),
    ] {
        let error = script.call::<String>((&ctx, url, options)).unwrap_err();
        let failure = error.downcast_ref::<HttpError>().expect("typed HTTP error");
        assert_eq!(failure.kind, "invalid", "{error}");
    }
    Ok(())
}

#[test]
fn cancelling_a_server_closes_its_listener_and_an_active_connection() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_http(&lua, &ctx)?;
    let connection = Rc::new(RefCell::new(None));
    let observed = connection.clone();
    lua.globals().raw_set(
        "connect",
        lua.create_function(move |_, url: String| {
            let addr: SocketAddr = url.strip_prefix("http://").unwrap().parse().unwrap();
            let mut client = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
            client.set_read_timeout(Some(Duration::from_secs(2)))?;
            client.write_all(b"GET /hold HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
            *observed.borrow_mut() = Some((addr, client));
            Ok(())
        })?,
    )?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local http = require("@fino/http")
local task = require("@fino/task")
local ctx = ...
return task.with_timeout(ctx, 3, function()
    return task.scope(ctx, function(scope)
        local server = http.listen(ctx, scope)
        connect(server.url)
        local exchange = server.accept()
        assert(exchange.target == "/hold")
        local writer = exchange.respond(200)
        assert(writer.write("first"))
        assert(scope.cancel())
    end)
end)
"#,
    )?;
    assert_eq!(script.call::<String>(ctx)?, "cancelled");
    let (addr, mut client) = connection.borrow_mut().take().unwrap();
    let mut drained = Vec::new();
    match client.read_to_end(&mut drained) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
        Err(error) => return Err(error.into()),
    }
    refused::assert_refused(&addr);
    Ok(())
}

#[test]
fn a_truncated_response_keeps_raising_a_structured_body_error() -> mlua::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let url = format!("http://{}", listener.local_addr()?);
    let worker = thread::spawn(move || -> io::Result<()> {
        let socket = accept(&listener)?;
        socket.set_nonblocking(false)?;
        socket.set_read_timeout(Some(Duration::from_secs(3)))?;
        let mut client = BufReader::new(socket);
        let mut line = String::new();
        loop {
            line.clear();
            let received = client.read_line(&mut line)?;
            if received == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            if line == "\r\n" {
                break;
            }
        }
        client
            .get_mut()
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nabc")
    });

    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_http(&lua, &ctx)?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local http = require("@fino/http")
local task = require("@fino/task")
local ctx, url = ...
return task.with_timeout(ctx, 4, function()
    return task.scope(ctx, function(scope)
        local response = http.request(ctx, scope, url)
        local ok, value = pcall(response.read, 2)
        while ok and value ~= nil do
            ok, value = pcall(response.read, 2)
        end
        assert(not ok, "truncated response returned clean EOF")
        local retry, failure = pcall(response.read, 2)
        assert(not retry and string.find(tostring(failure), "@fino/http: body:", 1, true), tostring(failure))
        error(failure, 0)
    end)
end)
"#,
    )?;
    let result = script.call::<String>((ctx, url)).unwrap_err();
    worker.join().unwrap()?;
    let error = result
        .downcast_ref::<HttpError>()
        .unwrap_or_else(|| panic!("expected a typed HTTP error: {result}"));
    assert_eq!(error.kind, "body", "{result}");
    Ok(())
}
