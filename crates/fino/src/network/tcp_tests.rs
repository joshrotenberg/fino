use std::{
    io::{Read, Write},
    net::{Shutdown, TcpListener},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

use mlua::Lua;

use super::*;
use crate::{
    DeadlineExceeded, InlineLanguage, InterruptHandle, TcpError, http, load_inline, loopback,
    standard_context, tcp,
};

#[test]
fn tcp_deadline_drops_late_resolution_and_fallback_reports_the_selected_peer() -> mlua::Result<()> {
    let late = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    late.set_nonblocking(true)?;
    let late_address = late.local_addr()?;
    let peer = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    peer.set_nonblocking(true)?;
    let peer_address = peer.local_addr()?;
    let (started, entered) = mpsc::channel();
    let (release, hold) = mpsc::channel();
    let hold = Mutex::new(hold);
    let looked_up = Arc::new(AtomicUsize::new(0));
    let observed = looked_up.clone();
    let resolver = Resolver {
        slots: Arc::new(Semaphore::new(1)),
        lookup: Arc::new(move |host, port| match host {
            "stalled.test." => {
                assert_eq!(port, late_address.port());
                started.send(()).unwrap();
                hold.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(8))
                    .unwrap();
                Ok(vec![late_address])
            }
            "ready.test." => {
                assert_eq!(port, peer_address.port());
                observed.fetch_add(1, Ordering::Relaxed);
                Ok(vec![
                    SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
                    peer_address,
                ])
            }
            "missing.test" => Err(io::ErrorKind::NotFound.into()),
            "empty.test" => Ok(vec![]),
            "unreachable.test" => Ok(vec![SocketAddr::from((Ipv4Addr::LOCALHOST, 0))]),
            host => panic!("unexpected lookup: {host}"),
        }),
    };

    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    ctx.raw_set(
        "tcp",
        tcp::module_with_resolver(&lua, None, resolver.clone())?,
    )?;
    ctx.raw_set(
        "http",
        http::module_with_resolver(&lua, None, resolver.clone())?,
    )?;
    let attempt = load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, host, port, timeout, useHttp = ...
local tcp = require("@fino/tcp")
local http = require("@fino/http")
local task = require("@fino/task")
return task.with_timeout(ctx, timeout, function()
    return task.scope(ctx, function(scope)
        if useHttp then
            http.request(ctx, scope, "http://" .. host .. ":" .. tostring(port))
        else
            tcp.connect(ctx, scope, host, port)
        end
    end)
end)
"#,
    )?;
    let failed = attempt
        .call::<()>((&ctx, "stalled.test.", late_address.port(), 1, false))
        .unwrap_err();
    assert!(
        failed.downcast_ref::<DeadlineExceeded>().is_some(),
        "{failed}"
    );
    entered
        .try_recv()
        .expect("TCP lookup started before its deadline");

    let queued = attempt
        .call::<()>((&ctx, "ready.test.", peer_address.port(), 0.2, true))
        .unwrap_err();
    assert!(
        queued.downcast_ref::<DeadlineExceeded>().is_some(),
        "{queued}"
    );
    assert_eq!(resolver.slots.available_permits(), 0);
    assert_eq!(looked_up.load(Ordering::Relaxed), 0);
    release.send(()).unwrap();

    for (name, kind) in [
        ("missing.test", "dns"),
        ("empty.test", "dns"),
        ("unreachable.test", "connect"),
    ] {
        let failed = attempt
            .call::<()>((&ctx, name, peer_address.port(), 2, false))
            .unwrap_err();
        assert_eq!(failed.downcast_ref::<TcpError>().unwrap().kind, kind);
    }

    let worker = thread::spawn(move || -> io::Result<()> {
        let mut client = loopback::accept(&peer)?;
        client.set_nonblocking(false)?;
        client.set_read_timeout(Some(Duration::from_secs(4)))?;
        client.set_write_timeout(Some(Duration::from_secs(4)))?;
        let mut bytes = Vec::new();
        client.read_to_end(&mut bytes)?;
        assert_eq!(&bytes, b"tcp\0\xff");
        client.write_all(&bytes)?;
        client.shutdown(Shutdown::Write)
    });
    let echo = load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, port = ...
local tcp = require("@fino/tcp")
local task = require("@fino/task")
return task.with_timeout(ctx, 3, function()
    return task.scope(ctx, function(scope)
        local stream = tcp.connect(ctx, scope, "ready.test.", port)
        assert(stream.remote_address.ip == "127.0.0.1" and stream.remote_address.port == port)
        stream.write("tcp\0\255")
        stream.shutdown_write()
        local reply = ""
        local part = stream.read()
        while part ~= nil do
            reply ..= part
            part = stream.read()
        end
        assert(reply == "tcp\0\255")
    end)
end)
"#,
    )?;
    let echoed = echo.call::<String>((ctx, peer_address.port()));
    let received = worker.join();
    assert_eq!(echoed?, "completed");
    received.unwrap()?;
    assert_eq!(looked_up.load(Ordering::Relaxed), 1);
    assert_eq!(late.accept().unwrap_err().kind(), io::ErrorKind::WouldBlock);
    Ok(())
}

#[test]
fn cancelling_a_tcp_dialer_releases_its_socket_slot_before_dns_returns() -> mlua::Result<()> {
    let late = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    late.set_nonblocking(true)?;
    let late_address = late.local_addr()?;
    let (started, entered) = mpsc::channel();
    let (release, hold) = mpsc::channel();
    let hold = Mutex::new(hold);
    let resolver = Resolver {
        slots: Arc::new(Semaphore::new(1)),
        lookup: Arc::new(move |host, port| {
            assert_eq!((host, port), ("cancel.test.", late_address.port()));
            started.send(()).unwrap();
            hold.lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(8))
                .unwrap();
            Ok(vec![late_address])
        }),
    };
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    ctx.raw_set(
        "tcp",
        tcp::module_with_resolver(&lua, None, resolver.clone())?,
    )?;
    lua.globals().raw_set(
        "lookup_started",
        lua.create_function(move |_, ()| Ok(entered.try_recv().is_ok()))?,
    )?;
    let lookup_slots = resolver.slots.clone();
    lua.globals().raw_set(
        "lookup_is_active",
        lua.create_function(move |_, ()| Ok(lookup_slots.available_permits() == 0))?,
    )?;
    lua.globals().raw_set(
        "release_lookup",
        lua.create_function(move |_, ()| {
            release.send(()).unwrap();
            Ok(())
        })?,
    )?;
    let run = load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, port = ...
local tcp = require("@fino/tcp")
local task = require("@fino/task")
return task.with_timeout(ctx, 4, function()
    return task.scope(ctx, function(scope)
        local dialer = scope.spawn(function()
            tcp.connect(ctx, scope, "cancel.test.", port)
            error("cancelled TCP dial resumed")
        end)
        while not lookup_started() do scope.wait(0.005) end
        local listeners = {}
        for index = 1, 31 do listeners[index] = tcp.listen(ctx, scope) end
        local opened, failure = pcall(tcp.listen, ctx, scope, nil)
        assert(not opened and string.find(tostring(failure), "@fino/tcp: busy:", 1, true))
        assert(dialer.cancel())
        while not opened do
            scope.wait(0.005)
            opened, failure = pcall(tcp.listen, ctx, scope, nil)
        end
        assert(lookup_is_active())
        release_lookup()
        while lookup_is_active() do scope.wait(0.005) end
        failure.close()
        for _, listener in listeners do listener.close() end
    end)
end)
"#,
    )?;
    assert_eq!(run.call::<String>((ctx, late_address.port()))?, "completed");
    assert_eq!(late.accept().unwrap_err().kind(), io::ErrorKind::WouldBlock);
    Ok(())
}
