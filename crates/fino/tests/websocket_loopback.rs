use std::{
    cell::RefCell,
    net::{Ipv4Addr, TcpListener as StdListener},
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
use futures_util::{SinkExt, StreamExt};
use tokio::{
    io::AsyncReadExt,
    net::{TcpListener, TcpStream},
};
use tokio_tungstenite::{
    WebSocketStream, accept_async, client_async,
    tungstenite::{
        Error as WsError, Message, client::IntoClientRequest, error::ProtocolError,
        protocol::frame::coding::CloseCode,
    },
};

#[path = "websocket_loopback/wss.rs"]
mod wss;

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
    "websocket echoed text, binary, and empty messages\n",
    "websocket handshake deadline settled\n",
    "websocket read deadline settled\n",
    "websocket scope cancellation settled\n",
    "websocket follow-up settled\n",
);

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/websocket-loopback.luau")
}

async fn assert_transport_closed(socket: &mut WebSocketStream<TcpStream>) {
    match socket.next().await {
        Some(Err(WsError::Protocol(ProtocolError::ResetWithoutClosingHandshake))) => {}
        Some(Err(WsError::Io(error))) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
        other => panic!("expected the scope to disconnect its peer: {other:?}"),
    }
}

fn peer() -> std::io::Result<(String, JoinHandle<()>)> {
    let listener = StdListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let url = format!("ws://{}/independent", listener.local_addr()?);
    let worker = thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let listener = TcpListener::from_std(listener).unwrap();
                tokio::time::timeout(Duration::from_secs(8), async {
                    let (mut stalled, _) = listener.accept().await.unwrap();
                    let mut request = Vec::new();
                    stalled.read_to_end(&mut request).await.unwrap();
                    assert!(request.starts_with(b"GET /independent?stall HTTP/1.1\r\n"));

                    for control in ["deadline", "cancel"] {
                        let (socket, _) = listener.accept().await.unwrap();
                        let mut ws = accept_async(socket).await.unwrap();
                        assert_eq!(ws.next().await.unwrap().unwrap(), Message::text(control));
                        assert_transport_closed(&mut ws).await;
                    }
                    let (socket, _) = listener.accept().await.unwrap();
                    let mut ws = accept_async(socket).await.unwrap();
                    let echoed = ws.next().await.unwrap().unwrap();
                    assert_eq!(echoed, Message::binary(b"echo\0\xff".to_vec()));
                    ws.send(echoed).await.unwrap();
                    let Message::Close(Some(frame)) = ws.next().await.unwrap().unwrap() else {
                        panic!("missing close frame");
                    };
                    assert_eq!(frame.code, CloseCode::Normal);
                    let mut bytes = [0; 1];
                    assert!(
                        tokio::time::timeout(
                            Duration::from_millis(75),
                            ws.get_mut().read(&mut bytes)
                        )
                        .await
                        .is_err(),
                        "the client disconnected before the peer replied to its Close frame"
                    );
                    ws.flush().await.unwrap();
                })
                .await
                .expect("WebSocket fixture timed out");
            });
    });
    Ok((url, worker))
}

#[test]
fn cli_checks_and_runs_the_scoped_websocket_fixture() -> std::io::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let fixture = fixture();
    let check = Command::new(cli).arg("check").arg(&fixture).output()?;
    assert!(check.status.success(), "{check:?}");
    let (url, worker) = peer()?;
    let output = Command::new(cli).arg(fixture).arg(url).output()?;
    assert!(output.status.success(), "{output:?}");
    worker.join().unwrap();
    assert_eq!(lf(&output.stdout), TRANSCRIPT.as_bytes());
    Ok(())
}

#[test]
fn embedded_websocket_runs_the_same_fixture_and_reuses_the_vm() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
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
    let Entry::Script(run) = fino::load_entry(&lua, &fixture())? else {
        panic!("expected a WebSocket script");
    };
    let missing = run.call::<()>((&ctx, lua.create_table()?)).unwrap_err();
    assert!(
        missing.to_string().contains("host does not provide HTTP"),
        "{missing}"
    );
    fino::install_http(&lua, &ctx)?;
    let (url, worker) = peer()?;
    run.call::<()>((ctx, lua.create_sequence_from([url])?))?;
    worker.join().unwrap();
    assert_eq!(&*transcript.borrow(), TRANSCRIPT);
    Ok(())
}

#[test]
fn ending_a_listener_closes_the_bound_port_and_its_accepted_socket() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_http(&lua, &ctx)?;
    let peer = Rc::new(RefCell::new(None));
    let observed = peer.clone();
    lua.globals().raw_set(
        "start_peer",
        lua.create_function(move |_, url: String| {
            let address: std::net::SocketAddr = url.strip_prefix("ws://").unwrap().parse().unwrap();
            let worker = thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(async {
                        tokio::time::timeout(Duration::from_secs(5), async {
                            let forbidden = TcpStream::connect(address).await.unwrap();
                            let mut request = url.as_str().into_client_request().unwrap();
                            request
                                .headers_mut()
                                .insert("origin", "https://example.test".parse().unwrap());
                            let error = client_async(request, forbidden).await.unwrap_err();
                            assert!(
                                matches!(error, WsError::Http(response) if response.status() == 403)
                            );

                            let socket = TcpStream::connect(address).await.unwrap();
                            let (mut socket, _) = client_async(url, socket).await.unwrap();
                            socket.send(Message::text("accepted")).await.unwrap();
                            assert_transport_closed(&mut socket).await;
                        })
                        .await
                        .unwrap();
                    });
            });
            *observed.borrow_mut() = Some((address, worker));
            Ok(())
        })?,
    )?;
    let run = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, closeExplicitly = ...
local task = require("@fino/task")
return task.with_timeout(ctx, 4, function()
    return task.scope(ctx, function(scope)
        local listener = require("@fino/http").listen_websocket(ctx, scope)
        start_peer(listener.url)
        local peer = listener.accept()
        assert(assert(peer.receive()).data == "accepted")
        if closeExplicitly then
            listener.close()
            peer.receive()
            error("closed listener left its socket readable")
        end
        assert(scope.cancel())
    end)
end)
"#,
    )?;
    for close_explicitly in [false, true] {
        let status = run.call::<String>((&ctx, close_explicitly));
        let (address, worker) = peer.borrow_mut().take().unwrap();
        worker.join().unwrap();
        let error =
            std::net::TcpStream::connect_timeout(&address, Duration::from_secs(1)).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::ConnectionRefused);
        if close_explicitly {
            let error = status.unwrap_err();
            assert_eq!(error.downcast_ref::<HttpError>().unwrap().kind, "closed");
        } else {
            assert_eq!(status?, "cancelled");
        }
    }
    Ok(())
}

#[test]
fn websocket_validates_its_endpoint_before_opening_a_connection() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_http(&lua, &ctx)?;
    let run = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, url = ...
return require("@fino/task").scope(ctx, function(scope)
    require("@fino/http").websocket(ctx, scope, url)
end)
"#,
    )?;
    for url in [
        "http://localhost",
        "wss://",
        "wss://localhost:",
        "ws://[::1]:65536",
        "ws://127.0.0.1:0",
        "ws://localhost:",
        "ws://localhost/#fragment",
        "ws://user@localhost",
    ] {
        let error = run.call::<()>((&ctx, url)).unwrap_err();
        assert_eq!(
            error.downcast_ref::<HttpError>().unwrap().kind,
            "invalid",
            "{url}"
        );
    }
    Ok(())
}
