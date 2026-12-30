use std::{
    cell::RefCell,
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    thread::{self, JoinHandle},
    time::Duration,
};

use fino::{
    Entry, InlineLanguage, InterruptHandle, TcpError,
    mlua::{self, Lua},
};

#[path = "support/loopback.rs"]
mod loopback;

/// Luau's native print and the piped REPL write through text-mode stdout,
/// which ends lines with CRLF on Windows (#213). Compare against LF there.
fn lf(stdout: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        String::from_utf8_lossy(stdout)
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        stdout.to_vec()
    }
}

const TRANSCRIPT: &str = concat!(
    "TCP echoed binary data after write half-close\n",
    "TCP deadline closed the stream\n",
    "TCP scope cancellation closed the stream\n",
    "TCP opened a follow-up in the same VM\n",
);

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/tcp-loopback.luau")
}

fn disconnect(peer: &mut TcpStream) {
    match peer.read(&mut [0; 1]) {
        Ok(0) => {}
        Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
        result => panic!("TCP scope left a live peer: {result:?}"),
    }
}

fn peer() -> io::Result<(String, JoinHandle<io::Result<()>>)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port().to_string();
    let worker = thread::spawn(move || {
        for expected in *b"DCN" {
            let mut socket = loopback::accept(&listener)?;
            socket.set_nonblocking(false)?;
            socket.set_read_timeout(Some(Duration::from_secs(4)))?;
            socket.set_write_timeout(Some(Duration::from_secs(4)))?;
            let mut marker = [0];
            socket.read_exact(&mut marker)?;
            assert_eq!(marker, [expected]);
            if expected == b'N' {
                let mut payload = Vec::new();
                socket.read_to_end(&mut payload)?;
                assert_eq!(payload, b"\0\xff");
                socket.write_all(b"next\0\xff")?;
                socket.shutdown(Shutdown::Write)?;
            } else {
                socket.write_all(b"started")?;
                disconnect(&mut socket);
            }
        }
        Ok(())
    });
    Ok((port, worker))
}

#[test]
fn cli_checks_the_tcp_fixture_and_releases_each_peer() -> io::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let entry = fixture();
    let checked = Command::new(cli).arg("check").arg(&entry).output()?;
    assert!(checked.status.success(), "{checked:?}");
    let (port, peer) = peer()?;
    let output = Command::new(cli).arg(entry).arg(port).output()?;
    let peer = peer.join();
    assert!(output.status.success(), "{output:?}");
    peer.unwrap()?;
    assert_eq!(lf(&output.stdout), TRANSCRIPT.as_bytes());
    Ok(())
}

#[test]
fn embedded_tcp_requires_a_grant_and_runs_the_same_fixture() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let Entry::Script(run) = fino::load_entry(&lua, &fixture())? else {
        panic!("expected a TCP script");
    };
    fino::install_http(&lua, &ctx)?;
    let missing = run.call::<()>((&ctx, lua.create_table()?)).unwrap_err();
    assert!(
        missing.to_string().contains("host does not provide TCP"),
        "{missing}"
    );
    fino::install_tcp(&lua, &ctx)?;
    let transcript = Rc::new(RefCell::new(String::new()));
    let observed = transcript.clone();
    lua.globals().raw_set(
        "print",
        lua.create_function(move |_, line: String| {
            let mut output = observed.borrow_mut();
            output.push_str(&line);
            output.push('\n');
            Ok(())
        })?,
    )?;
    let (port, peer) = peer()?;
    let result = run.call::<()>((ctx, lua.create_sequence_from([port])?));
    let peer = peer.join();
    result?;
    peer.unwrap()?;
    assert_eq!(&*transcript.borrow(), TRANSCRIPT);
    Ok(())
}

#[test]
fn cancelling_a_scope_releases_the_listener_and_its_accepted_stream() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_tcp(&lua, &ctx)?;
    let observed = Rc::new(RefCell::new(None));
    let workers = observed.clone();
    lua.globals().raw_set(
        "start_peer",
        lua.create_function(move |_, port: u16| {
            let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            let handle = thread::spawn(move || -> io::Result<()> {
                let mut peer = TcpStream::connect_timeout(&address, Duration::from_secs(2))?;
                peer.set_read_timeout(Some(Duration::from_secs(4)))?;
                peer.write_all(b"x")?;
                disconnect(&mut peer);
                Ok(())
            });
            *workers.borrow_mut() = Some((address, handle));
            Ok(())
        })?,
    )?;
    let run = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx = ...
local task = require("@fino/task")
local tcp = require("@fino/tcp")
return task.with_timeout(ctx, 4, function()
    return task.scope(ctx, function(scope)
        local server = tcp.listen(ctx, scope)
        start_peer(server.address.port)
        local socket = server.accept()
        assert(socket.read(1) == "x")
        assert(scope.cancel())
    end)
end)
"#,
    )?;
    assert_eq!(run.call::<String>(ctx)?, "cancelled");
    let (address, peer) = observed.borrow_mut().take().unwrap();
    peer.join().unwrap()?;
    let error = TcpStream::connect_timeout(&address, Duration::from_secs(1)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::ConnectionRefused);
    Ok(())
}

#[test]
fn accepting_at_capacity_waits_for_a_socket_slot() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_tcp(&lua, &ctx)?;
    let run = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx = ...
local task = require("@fino/task")
local tcp = require("@fino/tcp")
return task.with_timeout(ctx, 4, function()
    return task.scope(ctx, function(scope)
        local listener = tcp.listen(ctx, scope)
        local held = {}
        for index = 1, 15 do
            held[index] = tcp.connect(ctx, scope, listener.address.ip, listener.address.port)
            held[15 + index] = listener.accept()
        end
        local client = tcp.connect(ctx, scope, listener.address.ip, listener.address.port)
        local madeRoom = false
        scope.defer(function()
            held[1].close()
            madeRoom = true
        end)
        local peer = listener.accept()
        assert(madeRoom and peer.remote_address.port == client.local_address.port)
        peer.write("x")
        assert(client.read(1) == "x")
    end)
end)
"#,
    )?;
    assert_eq!(run.call::<String>(ctx)?, "completed");
    Ok(())
}

#[test]
fn cancelling_only_the_dialer_closes_its_pending_connection() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let run = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx = ...
local task = require("@fino/task")
local tcp = require("@fino/tcp")
local closed = false
ctx.tcp = {
    connect = function()
        return {
            poll_connect = function() return nil end,
            close = function() closed = true end,
        }
    end,
}
return task.with_timeout(ctx, 2, function()
    return task.scope(ctx, function(scope)
        local dialer = scope.spawn(function()
            tcp.connect(ctx, scope, "localhost", 80)
            error("cancelled dial resumed")
        end)
        assert(dialer.cancel())
        while not closed do
            scope.wait(0.005)
        end
        assert(closed)
    end)
end)
"#,
    )?;
    assert_eq!(run.call::<String>(ctx)?, "completed");
    Ok(())
}

#[test]
fn tcp_rejects_malformed_endpoints_before_connecting() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_tcp(&lua, &ctx)?;
    let run = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, host, port = ...
return require("@fino/task").scope(ctx, function(scope)
    require("@fino/tcp").connect(ctx, scope, host, port)
end)
"#,
    )?;
    for (host, port) in [
        ("localhost", 0.0),
        ("localhost", 65536.0),
        ("localhost", 1.5),
        ("", 80.0),
        ("127.1", 80.0),
        ("2130706433", 80.0),
        ("0x7f000001", 80.0),
        ("[localhost]", 80.0),
        ("fe80::1%lo0", 80.0),
        ("http://localhost", 80.0),
        ("user@localhost", 80.0),
        ("localhost:80", 80.0),
        ("localhost\0", 80.0),
    ] {
        let error = run.call::<()>((&ctx, host, port)).unwrap_err();
        assert_eq!(
            error.downcast_ref::<TcpError>().unwrap().kind,
            "invalid",
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn unknown_connect_options_fail_before_starting_a_connection() -> mlua::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_tcp(&lua, &ctx)?;
    fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, port = ...
local task = require("@fino/task")
local tcp = require("@fino/tcp")
task.with_timeout(ctx, 2, function()
    task.scope(ctx, function(scope)
        for key, shown in {ssl = "ssl", TLS = "TLS", timeout = "timeout", [1] = "1"} :: {[any]: string} do
            for _, options in {{[key] = true}, {tls = false, ttl = 64, [key] = true}} do
                local ok, err = pcall(tcp.connect, ctx, scope, "127.0.0.1", port, options)
                local expected = `tcp.connect: unknown option {shown}, expected tls or ttl`
                assert(not ok and string.find(tostring(err), expected, 1, true), tostring(err))
            end
        end
    end)
end)
"#,
    )?
    .call::<()>((&ctx, port))?;
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    Ok(())
}

#[test]
fn invalid_ttl_values_fail_before_starting_a_connection() -> mlua::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_tcp(&lua, &ctx)?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, port, value = ...
local task = require("@fino/task")
local tcp = require("@fino/tcp")
task.with_timeout(ctx, 2, function()
    task.scope(ctx, function(scope)
        tcp.connect(ctx, scope, "127.0.0.1", port, {ttl = value})
    end)
end)
"#,
    )?;
    for value in [
        mlua::Value::Integer(0),
        mlua::Value::Integer(-1),
        mlua::Value::Integer(256),
        mlua::Value::Number(4_294_967_295.0),
        mlua::Value::Number(1.5),
        mlua::Value::Number(f64::NAN),
        mlua::Value::Number(f64::INFINITY),
        mlua::Value::String(lua.create_string("64")?),
        mlua::Value::Boolean(true),
    ] {
        let error = script.call::<()>((&ctx, port, value)).unwrap_err();
        let error = error.downcast_ref::<TcpError>().unwrap();
        assert_eq!(error.kind, "invalid");
        assert!(error.to_string().contains("TTL must be an integer"));
    }
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    Ok(())
}
