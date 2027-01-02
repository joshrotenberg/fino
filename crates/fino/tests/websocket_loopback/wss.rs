use std::{
    future::Future,
    net::{IpAddr, ToSocketAddrs},
    sync::Arc,
};

use rustls::{ServerConfig, version};
use tokio::io::AsyncWriteExt;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::handshake::server::{Request, Response},
};

use super::*;

#[path = "../http_loopback/certificates.rs"]
mod certificates;
use certificates::Certificates;

const ECHO: &str = "websocket: text and binary echoes";

fn entry() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/websocket-client.luau")
}

fn endpoint<F: Future<Output = ()>>(
    hostname: &str,
    handler: impl FnOnce(TcpStream) -> F + Send + 'static,
) -> std::io::Result<(String, JoinHandle<()>)> {
    let listener = StdListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let url = format!(
        "wss://{hostname}:{}/echo?kind=tls",
        listener.local_addr()?.port()
    );
    let worker = thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let listener = TcpListener::from_std(listener).unwrap();
                tokio::time::timeout(Duration::from_secs(8), async {
                    let (socket, _) = listener.accept().await.unwrap();
                    handler(socket).await;
                })
                .await
                .expect("WSS peer timed out");
            });
    });
    Ok((url, worker))
}

fn echo_peer(
    hostname: &str,
    config: Arc<ServerConfig>,
    trusted: bool,
) -> std::io::Result<(String, JoinHandle<()>)> {
    let host = hostname.to_owned();
    endpoint(hostname, move |socket| async move {
        let port = socket.local_addr().unwrap().port();
        let acceptor = TlsAcceptor::from(config.clone());
        let connected = acceptor.accept(socket).await;
        if !trusted {
            assert!(
                connected.is_err(),
                "peer unexpectedly trusted the certificate"
            );
            return;
        }
        let stream = connected.unwrap();
        let sni = host
            .parse::<std::net::IpAddr>()
            .is_err()
            .then(|| host.trim_end_matches('.'));
        assert_eq!(stream.get_ref().1.server_name(), sni);
        let alpn = (!config.alpn_protocols.is_empty()).then_some(b"http/1.1".as_slice());
        assert_eq!(stream.get_ref().1.alpn_protocol(), alpn);
        let mut ws = accept_hdr_async(stream, |request: &Request, response: Response| {
            assert_eq!(
                request.uri().path_and_query().unwrap().as_str(),
                "/echo?kind=tls"
            );
            assert_eq!(request.headers()["host"], format!("{host}:{port}"));
            Ok(response)
        })
        .await
        .unwrap();
        for expected in [
            Message::text("loopback · echo"),
            Message::binary(b"echo\0\xff".to_vec()),
        ] {
            let message = ws.next().await.unwrap().unwrap();
            assert_eq!(message, expected);
            ws.send(message).await.unwrap();
        }
        assert!(ws.next().await.unwrap().unwrap().is_close());
        ws.flush().await.unwrap();
        let mut tls = ws.into_inner();
        let mut remaining = Vec::new();
        tls.read_to_end(&mut remaining)
            .await
            .expect("WSS client must send a TLS close notification after the WebSocket handshake");
        assert!(remaining.is_empty());
    })
}

#[test]
fn cli_uses_shared_tls_trust_and_validates_the_wss_hostname() -> std::io::Result<()> {
    let ca = Certificates::new("localhost", &version::TLS13);
    let bundle = tempfile::NamedTempFile::new()?;
    std::fs::write(bundle.path(), &ca.root_pem)?;
    let cli = env!("CARGO_BIN_EXE_fino");
    let entry = entry();
    let checked = Command::new(cli).arg("check").arg(&entry).output()?;
    assert!(checked.status.success(), "{checked:?}");

    let localhost = if ("localhost.", 0).to_socket_addrs().is_ok_and(|addresses| {
        let addresses: Vec<_> = addresses.map(|address| address.ip()).collect();
        addresses.contains(&IpAddr::V4(Ipv4Addr::LOCALHOST))
            && addresses.iter().all(IpAddr::is_loopback)
    }) {
        "localhost."
    } else {
        "localhost"
    };
    for (name, trust, expected_error) in [
        ("localhost", false, Some("UnknownIssuer")),
        ("127.0.0.1", true, Some("certificate not valid for name")),
        (localhost, true, None),
    ] {
        let (url, server) = echo_peer(name, ca.server.clone(), expected_error.is_none())?;
        let mut command = Command::new(cli);
        command.arg(&entry).arg(url).env_remove("FINO_HTTP_CA_FILE");
        if trust {
            command.env("FINO_HTTP_CA_FILE", bundle.path());
        }
        let output = command.output()?;
        let observed = server.join();
        if let Some(reason) = expected_error {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !output.status.success()
                    && stderr.contains("@fino/http: tls:")
                    && stderr.contains(reason),
                "{output:?}"
            );
        } else {
            assert!(output.status.success(), "{output:?}");
            assert_eq!(lf(&output.stdout), format!("{ECHO}\n").into_bytes());
        }
        observed.unwrap();
    }
    Ok(())
}

#[test]
fn embedded_wss_distinguishes_upgrade_failure_and_stalled_tls_then_reuses_the_vm()
-> mlua::Result<()> {
    let ca = Certificates::new("127.0.0.1", &version::TLS12);
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_http_with_ca(&lua, &ctx, ca.root_pem.as_bytes())?;
    let attempt = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, url, deadline = ...
local http = require("@fino/http")
local task = require("@fino/task")
return task.with_timeout(ctx, deadline, function()
    return task.scope(ctx, function(scope)
        http.websocket(ctx, scope, url)
    end)
end)
"#,
    )?;

    let config = ca.server.clone();
    let downgrade = StdListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    downgrade.set_nonblocking(true)?;
    let location = format!("ws://{}/downgrade", downgrade.local_addr()?);
    let (url, wrong_upgrade) = endpoint("127.0.0.1", move |socket| async move {
        let mut stream = TlsAcceptor::from(config).accept(socket).await.unwrap();
        let mut request = vec![];
        while !request.ends_with(b"\r\n\r\n") {
            request.push(stream.read_u8().await.unwrap());
            assert!(request.len() < 4_096);
        }
        assert!(
            request.starts_with(b"GET /?kind=tls HTTP/1.1\r\n"),
            "{}",
            String::from_utf8_lossy(&request)
        );
        stream
            .write_all(
                format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .unwrap();
    })?;
    let url = url.replace("/echo?", "?");
    let error = attempt.call::<()>((&ctx, url, 3)).unwrap_err();
    assert_eq!(
        error.downcast_ref::<HttpError>().unwrap().kind,
        "websocket_handshake"
    );
    wrong_upgrade.join().unwrap();
    assert_eq!(
        downgrade.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );

    let (url, stalled) = endpoint("127.0.0.1", |mut socket| async move {
        let mut hello = vec![];
        socket.read_to_end(&mut hello).await.unwrap();
        assert_eq!(hello.first(), Some(&22));
    })?;
    let error = attempt.call::<()>((&ctx, url, 1)).unwrap_err();
    assert!(
        error.downcast_ref::<fino::DeadlineExceeded>().is_some(),
        "{error}"
    );
    stalled.join().unwrap();

    let transcript = Rc::new(RefCell::new(Vec::new()));
    let observed = transcript.clone();
    lua.globals().raw_set(
        "print",
        lua.create_function(move |_, line: String| {
            observed.borrow_mut().push(line);
            Ok(())
        })?,
    )?;
    let Entry::Script(run) = fino::load_entry(&lua, &entry())? else {
        panic!("expected a WebSocket client script");
    };
    let (url, follow_up) = echo_peer("127.0.0.1", ca.server, true)?;
    run.call::<()>((ctx, lua.create_sequence_from([url])?))?;
    follow_up.join().unwrap();
    assert_eq!(&*transcript.borrow(), &[ECHO]);
    Ok(())
}
