use std::{
    cell::Cell,
    net::TcpListener,
    path::Path,
    rc::Rc,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use mlua::Lua;
use rustls::version;

use super::*;
use crate::{
    DeadlineExceeded, Entry, InlineLanguage, InterruptHandle,
    http::{HttpError, module_with_resolver, tls},
    load_entry, load_inline, standard_context,
};

#[path = "../../tests/http_loopback/peer.rs"]
pub(super) mod peer;

#[tokio::test]
async fn a_queued_lookup_runs_when_capacity_is_restored() {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, 80));
    let resolver = Resolver {
        slots: Arc::new(Semaphore::new(1)),
        lookup: Arc::new(move |_, _| Ok(vec![address])),
    };
    let permit = resolver.slots.clone().try_acquire_owned().unwrap();
    let mut lookup = std::pin::pin!(resolver.lookup("queued.test".into(), 80));
    assert!(
        tokio::time::timeout(Duration::ZERO, &mut lookup)
            .await
            .is_err()
    );
    drop(permit);
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), lookup)
            .await
            .unwrap()
            .unwrap(),
        [address]
    );
}

#[test]
fn websocket_schemes_share_the_system_resolver_and_pick_their_default_ports() -> mlua::Result<()> {
    let (requests, observed) = mpsc::channel();
    let resolver = Resolver {
        slots: Arc::new(Semaphore::new(1)),
        lookup: Arc::new(move |host, port| {
            requests.send((host.to_owned(), port)).unwrap();
            Err(io::ErrorKind::NotFound.into())
        }),
    };
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    ctx.raw_set("http", module_with_resolver(&lua, None, resolver)?)?;
    let run = load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, url = ...
local http = require("@fino/http")
local task = require("@fino/task")
return task.with_timeout(ctx, 2, function()
    return task.scope(ctx, function(scope)
        http.websocket(ctx, scope, url)
    end)
end)
"#,
    )?;
    for (url, port) in [("ws://resolver.test./", 80), ("wss://resolver.test./", 443)] {
        let error = run.call::<()>((&ctx, url)).unwrap_err();
        assert_eq!(error.downcast_ref::<HttpError>().unwrap().kind, "dns");
        assert_eq!(
            observed.try_recv().unwrap(),
            ("resolver.test.".into(), port)
        );
    }
    Ok(())
}

#[test]
fn lookup_deadline_releases_the_scope_and_ignores_the_late_address() -> mlua::Result<()> {
    let late_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    late_listener.set_nonblocking(true)?;
    let late_address = late_listener.local_addr()?;
    let (started, entered) = mpsc::channel();
    let (release, hold) = mpsc::channel();
    let hold = Mutex::new(hold);
    let resolved = Arc::new(AtomicUsize::new(0));
    let looked_up = resolved.clone();
    let resolver = Resolver {
        slots: Arc::new(Semaphore::new(1)),
        lookup: Arc::new(move |host, port| match host {
            "stalled.test" => {
                assert_eq!(port, late_address.port());
                started.send(()).unwrap();
                hold.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(8))
                    .unwrap();
                Ok(vec![late_address])
            }
            "ready.test." => {
                looked_up.fetch_add(1, Ordering::Relaxed);
                Ok(vec![
                    SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
                    SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                ])
            }
            "missing.test" => Err(io::ErrorKind::NotFound.into()),
            "empty.test" => Ok(Vec::new()),
            other => panic!("unexpected lookup: {other}"),
        }),
    };
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    let cert = peer::Certificates::new("ready.test", &version::TLS13);
    let trust = tls::custom_ca(cert.root_pem.as_bytes()).map_err(mlua::Error::external)?;
    ctx.raw_set(
        "http",
        module_with_resolver(&lua, Some(trust), resolver.clone())?,
    )?;
    let request = load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local http = require("@fino/http")
local task = require("@fino/task")
local ctx, url, timeout = ...
return task.with_timeout(ctx, timeout, function()
    return task.scope(ctx, function(scope)
        http.request(ctx, scope, url)
    end)
end)
"#,
    )?;
    let error = request
        .call::<()>((
            &ctx,
            format!("http://stalled.test:{}", late_address.port()),
            1,
        ))
        .unwrap_err();
    assert!(
        error.downcast_ref::<DeadlineExceeded>().is_some(),
        "{error}"
    );
    entered
        .try_recv()
        .expect("lookup started before the deadline");

    let error = request
        .call::<()>((&ctx, "http://ready.test.", 0.2))
        .unwrap_err();
    assert!(
        error.downcast_ref::<DeadlineExceeded>().is_some(),
        "{error}"
    );
    assert_eq!(resolver.slots.available_permits(), 0);
    assert_eq!(resolved.load(Ordering::Relaxed), 0);
    release.send(()).unwrap();
    let until = Instant::now() + Duration::from_secs(2);
    while resolver.slots.available_permits() == 0 {
        assert!(Instant::now() < until, "lookup failed to release its slot");
        thread::sleep(Duration::from_millis(1));
    }

    for name in ["missing.test", "empty.test"] {
        let error = request
            .call::<()>((&ctx, format!("http://{name}"), 2))
            .unwrap_err();
        assert_eq!(error.downcast_ref::<HttpError>().unwrap().kind, "dns");
    }

    let printed = Rc::new(Cell::new(false));
    let observed = printed.clone();
    lua.globals().raw_set(
        "print",
        lua.create_function(move |_, value: mlua::LuaString| {
            assert_eq!(value.as_bytes().as_ref(), b"TLS\0\xff");
            observed.set(true);
            Ok(())
        })?,
    )?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/https-client.luau");
    let Entry::Script(follow_up) = load_entry(&lua, &fixture)? else {
        panic!("expected a script");
    };
    let (url, server) = peer::tls_endpoint(&cert.server, "ready.test.", true)?;
    let result = follow_up.call::<()>((ctx, lua.create_sequence_from([url])?));
    let served = server.join();
    result?;
    served.unwrap()?;
    assert!(printed.get());
    assert_eq!(resolved.load(Ordering::Relaxed), 1, "redirect repeated DNS");
    assert_eq!(
        late_listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    Ok(())
}
