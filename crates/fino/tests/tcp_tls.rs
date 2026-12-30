use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    thread::{self, JoinHandle},
    time::Duration,
};

use fino::{
    Entry, InlineLanguage, InterruptHandle, TcpError,
    mlua::{self, Lua},
};
use rustls::{ServerConfig, ServerConnection, StreamOwned, version};

#[path = "http_loopback/certificates.rs"]
mod certificates;
#[path = "support/loopback.rs"]
mod loopback;

use certificates::Certificates;

/// `print` in a file run writes CRLF on Windows, like Luau's native print
/// (#213). Compare against LF there. `-i` and `-e` runs write LF everywhere,
/// so compare their output exactly.
fn lf(stdout: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        String::from_utf8_lossy(stdout)
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        stdout.to_vec()
    }
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/tcp-tls.luau")
}

fn listener() -> io::Result<TcpListener> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

fn accept(listener: &TcpListener) -> io::Result<TcpStream> {
    let socket = loopback::accept(listener)?;
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(Duration::from_secs(4)))?;
    socket.set_write_timeout(Some(Duration::from_secs(4)))?;
    Ok(socket)
}

fn stalled_handshake() -> io::Result<(u16, JoinHandle<io::Result<()>>)> {
    let listener = listener()?;
    let port = listener.local_addr()?.port();
    let peer = thread::spawn(move || {
        let mut socket = accept(&listener)?;
        let mut bytes = Vec::new();
        socket.read_to_end(&mut bytes)?;
        assert_eq!(
            bytes.first(),
            Some(&22),
            "expected a ClientHello before EOF"
        );
        Ok(())
    });
    Ok((port, peer))
}

fn tls_peer(
    config: &Arc<ServerConfig>,
    sni: Option<&'static str>,
    trusted: bool,
) -> io::Result<(u16, JoinHandle<io::Result<()>>)> {
    let listener = listener()?;
    let port = listener.local_addr()?.port();
    let config = config.clone();
    let peer = thread::spawn(move || {
        let mut socket = accept(&listener)?;
        let mut session = ServerConnection::new(config).unwrap();
        if !trusted {
            let error = session.complete_io(&mut socket).unwrap_err();
            assert!(
                matches!(
                    error.kind(),
                    io::ErrorKind::InvalidData
                        | io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::ConnectionAborted
                ),
                "{error}"
            );
            return Ok(());
        }

        session.complete_io(&mut socket)?;
        assert_eq!(session.server_name(), sni);
        assert_eq!(
            session.alpn_protocol(),
            None,
            "raw TLS should omit HTTP ALPN"
        );
        let mut stream = StreamOwned::new(session, socket);
        stream.write_all(b"ready")?;
        let mut received = Vec::new();
        // Rustls reports UnexpectedEof if the client closes without close_notify.
        stream.read_to_end(&mut received)?;
        assert_eq!(received, b"tls\0\xff".repeat(14_400));
        stream.write_all(&received)?;
        stream.conn.send_close_notify();
        stream.flush()
    });
    Ok((port, peer))
}

#[test]
fn cli_tls_checks_dns_identity_and_recovers_after_a_handshake_deadline() -> io::Result<()> {
    let fixture = fixture();
    let cli = env!("CARGO_BIN_EXE_fino");
    let checked = Command::new(cli).arg("check").arg(&fixture).output()?;
    assert!(checked.status.success(), "{checked:?}");
    let certificates = Certificates::new("localhost", &version::TLS13);
    let ca_file = tempfile::NamedTempFile::new()?;
    std::fs::write(ca_file.path(), &certificates.root_pem)?;
    let (stalled, blocked) = stalled_handshake()?;
    let (port, peer) = tls_peer(&certificates.server, Some("localhost"), true)?;

    let result = Command::new(cli)
        .arg(fixture)
        .args(["localhost", &port.to_string(), &stalled.to_string()])
        .env("FINO_TCP_CA_FILE", ca_file.path())
        .output()?;
    let blocked = blocked.join();
    let peer = peer.join();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        lf(&result.stdout),
        b"TCP TLS handshake deadline settled\nTCP TLS echoed binary data after write half-close\n"
    );
    blocked.unwrap()?;
    peer.unwrap()?;
    Ok(())
}

#[test]
fn embedded_tls_rejects_unknown_roots_and_wrong_identity_and_accepts_an_ip_san() -> mlua::Result<()>
{
    let certificates = Certificates::new("127.0.0.1", &version::TLS12);
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let bad_ca = fino::install_tcp_with_ca(&lua, &ctx, b"invalid PEM").unwrap_err();
    assert_eq!(
        bad_ca.downcast_ref::<TcpError>().unwrap().kind,
        "tls_config"
    );
    assert!(ctx.raw_get::<mlua::Value>("tcp")?.is_nil());

    let attempt = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, host, port = ...
local task = require("@fino/task")
local tcp = require("@fino/tcp")
task.with_timeout(ctx, 4, function()
    task.scope(ctx, function(scope)
        tcp.connect(ctx, scope, host, port, {tls = true})
    end)
end)
"#,
    )?;
    fino::install_http_with_ca(&lua, &ctx, certificates.root_pem.as_bytes())?;
    fino::install_tcp(&lua, &ctx)?;
    for (hostname, reason, custom) in [
        ("127.0.0.1", "UnknownIssuer", false),
        ("localhost", "certificate not valid for name", true),
    ] {
        if custom {
            fino::install_tcp_with_ca(&lua, &ctx, certificates.root_pem.as_bytes())?;
        }
        let (port, peer) = tls_peer(&certificates.server, None, false)?;
        let result = attempt.call::<()>((&ctx, hostname, port));
        let observed = peer.join();
        let error = result.unwrap_err();
        assert_eq!(error.downcast_ref::<TcpError>().unwrap().kind, "tls");
        assert!(error.to_string().contains(reason), "{error}");
        observed.unwrap()?;
    }

    let Entry::Script(script) = fino::load_entry(&lua, &fixture())? else {
        panic!("expected a TCP TLS script");
    };
    let (stalled, blocked) = stalled_handshake()?;
    let (port, peer) = tls_peer(&certificates.server, None, true)?;
    let result = script.call::<()>((
        ctx,
        lua.create_sequence_from(["127.0.0.1", &port.to_string(), &stalled.to_string()])?,
    ));
    let blocked = blocked.join();
    let observed = peer.join();
    result?;
    blocked.unwrap()?;
    observed.unwrap()?;
    Ok(())
}

#[test]
fn a_truncated_tls_stream_reports_read_failure_until_closed() -> mlua::Result<()> {
    let certificates = Certificates::new("localhost", &version::TLS13);
    let listener = listener()?;
    let port = listener.local_addr()?.port();
    let config = certificates.server.clone();
    let peer = thread::spawn(move || -> io::Result<()> {
        let socket = accept(&listener)?;
        let session = ServerConnection::new(config).unwrap();
        let mut stream = StreamOwned::new(session, socket);
        stream.write_all(b"partial")?;
        stream.flush()?;
        // Close the TCP write side without sending a TLS close_notify.
        stream.sock.shutdown(std::net::Shutdown::Write)
    });
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_tcp_with_ca(&lua, &ctx, certificates.root_pem.as_bytes())?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, port = ...
local task = require("@fino/task")
local tcp = require("@fino/tcp")
task.with_timeout(ctx, 4, function()
    task.scope(ctx, function(scope)
        local occupied = {}
        for index = 1, 31 do
            occupied[index] = tcp.listen(ctx, scope)
        end
        local stream = tcp.connect(ctx, scope, "localhost", port, {tls = true})
        local received = ""
        while #received < 7 do
            received ..= assert(stream.read(7 - #received))
        end
        assert(received == "partial")
        for _ = 1, 2 do
            local ok, reason = pcall(stream.read)
            local message = tostring(reason)
            assert(not ok and string.find(message, "@fino/tcp: read:", 1, true)
                and string.find(message, "close_notify", 1, true), message)
        end
        local replacement = tcp.listen(ctx, scope)
        replacement.close()
        stream.close()
        assert(stream.read() == nil)
        for _, listener in occupied do
            listener.close()
        end
    end)
end)
"#,
    )?;
    let result = script.call::<()>((ctx, port));
    let observed = peer.join();
    result?;
    observed.unwrap()?;
    Ok(())
}

/// Write far more than the socket buffers hold to a peer that starts
/// reading after `delay`, so the writer has to wait for the socket.
fn large_tls_write(
    protocol: &'static rustls::SupportedProtocolVersion,
    delay: Duration,
) -> mlua::Result<()> {
    const BLOCK: &[u8] = b"0123456789abcdef";
    const BLOCKS: usize = 1024 * 1024;
    let certificates = Certificates::new("localhost", protocol);
    let listener = listener()?;
    let port = listener.local_addr()?.port();
    let config = certificates.server.clone();
    let peer = thread::spawn(move || -> io::Result<()> {
        let mut socket = accept(&listener)?;
        let mut session = ServerConnection::new(config).unwrap();
        // A TLS 1.3 server also sends session tickets here, which the
        // writing client leaves unread.
        session.complete_io(&mut socket)?;
        thread::sleep(delay);
        let mut stream = StreamOwned::new(session, socket);
        let mut received = Vec::new();
        stream.read_to_end(&mut received)?;
        assert_eq!(received.len(), BLOCK.len() * BLOCKS);
        assert!(received.chunks(BLOCK.len()).all(|chunk| chunk == BLOCK));
        stream.write_all(received.len().to_string().as_bytes())?;
        stream.conn.send_close_notify();
        stream.flush()
    });
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_tcp_with_ca(&lua, &ctx, certificates.root_pem.as_bytes())?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, port, blocks = ...
local task = require("@fino/task")
local tcp = require("@fino/tcp")
task.with_timeout(ctx, 30, function()
    task.scope(ctx, function(scope)
        local stream = tcp.connect(ctx, scope, "localhost", port, {tls = true})
        local payload = string.rep("0123456789abcdef", blocks)
        stream.write(payload)
        stream.shutdown_write()
        local reply = ""
        while true do
            local data = stream.read()
            if data == nil then
                break
            end
            reply ..= data
        end
        assert(reply == tostring(#payload), reply)
    end)
end)
"#,
    )?;
    let started = std::time::Instant::now();
    let cpu = thread_cpu();
    let result = script.call::<()>((ctx, port, BLOCKS));
    let used = thread_cpu().zip(cpu).map(|(after, before)| after - before);
    let observed = peer.join();
    result?;
    observed.unwrap()?;
    // While the peer is not reading, the writer sleeps instead of retrying.
    // The transfer itself needs a small fraction of a second of CPU.
    let waited = delay.as_secs_f64();
    assert!(
        started.elapsed().as_secs_f64() >= waited,
        "the peer cannot have read the payload yet"
    );
    if let Some(used) = used
        && waited >= 1.0
    {
        assert!(
            used < waited * 0.5,
            "writing used {used} s of CPU while the peer waited {waited} s"
        );
    }
    Ok(())
}

#[test]
fn closing_a_tls_1_3_stream_after_its_last_write_delivers_everything() -> mlua::Result<()> {
    const BLOCKS: usize = 512 * 1024;
    let certificates = Certificates::new("localhost", &version::TLS13);
    let listener = listener()?;
    let port = listener.local_addr()?.port();
    let config = certificates.server.clone();
    let peer = thread::spawn(move || -> io::Result<usize> {
        let mut socket = accept(&listener)?;
        let mut session = ServerConnection::new(config).unwrap();
        // The server's session tickets go out here. The client never reads.
        session.complete_io(&mut socket)?;
        let mut stream = StreamOwned::new(session, socket);
        // Read slowly, so the client still has bytes on their way when it
        // closes the stream.
        let mut buffer = vec![0; 256 * 1024];
        let mut received = 0;
        loop {
            match stream.read(&mut buffer)? {
                0 => return Ok(received),
                count => received += count,
            }
            thread::sleep(Duration::from_millis(10));
        }
    });
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_tcp_with_ca(&lua, &ctx, certificates.root_pem.as_bytes())?;
    fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, port, blocks = ...
local task = require("@fino/task")
local tcp = require("@fino/tcp")
task.with_timeout(ctx, 30, function()
    task.scope(ctx, function(scope)
        local stream = tcp.connect(ctx, scope, "localhost", port, {tls = true})
        stream.write(string.rep("0123456789abcdef", blocks))
        stream.shutdown_write()
        stream.close()
    end)
end)
"#,
    )?
    .call::<()>((ctx, port, BLOCKS))?;
    // Everything written arrives, and the stream ends in order.
    let received = peer.join().unwrap()?;
    assert_eq!(received, 16 * BLOCKS);
    Ok(())
}

/// Seconds of CPU the calling thread has used, where the platform reports it.
fn thread_cpu() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/thread-self/stat").ok()?;
    let fields: Vec<&str> = stat.rsplit(')').next()?.split_whitespace().collect();
    let ticks = |index: usize| fields.get(index)?.parse::<f64>().ok();
    Some((ticks(11)? + ticks(12)?) / 100.0)
}

#[test]
fn a_large_tls_1_2_write_waits_for_a_slow_reader_without_spinning() -> mlua::Result<()> {
    large_tls_write(&version::TLS12, Duration::from_secs(2))
}

#[test]
fn a_large_tls_1_3_write_waits_for_a_slow_reader_without_spinning() -> mlua::Result<()> {
    large_tls_write(&version::TLS13, Duration::from_secs(2))
}

#[test]
fn a_large_tls_write_reaches_a_peer_that_reads_at_once() -> mlua::Result<()> {
    for protocol in [&version::TLS12, &version::TLS13] {
        for _ in 0..3 {
            large_tls_write(protocol, Duration::ZERO)?;
        }
    }
    Ok(())
}

fn pinned_runner(variable: &str, version: &str) -> PathBuf {
    let path =
        PathBuf::from(std::env::var_os(variable).unwrap_or_else(|| panic!("set {variable}")));
    let result = Command::new(&path)
        .arg("--version")
        .output()
        .expect("run pinned release");
    assert!(result.status.success(), "{result:?}");
    assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), version);
    path
}

#[test]
#[ignore = "requires pinned Lune and Lute executables"]
fn pinned_tcp_tls_private_ca() -> io::Result<()> {
    let lune = pinned_runner("FINO_COMPAT_LUNE", "lune 0.11.2");
    let lute = pinned_runner("FINO_COMPAT_LUTE", "1.0.0");
    let scripts = fixture().with_file_name("runtime-compat");
    let result = Command::new(lute)
        .arg("run")
        .arg(scripts.join("lute-tcp.luau"))
        .output()?;
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"tcp: no public raw TCP surface\n");

    let certificates = Certificates::new("localhost", &version::TLS13);
    let ca_file = tempfile::NamedTempFile::new()?;
    std::fs::write(ca_file.path(), &certificates.root_pem)?;
    for supply_ca in [false, true] {
        let (port, peer) = tls_peer(&certificates.server, Some("localhost"), false)?;
        let mut command = Command::new(&lune);
        command
            .arg("run")
            .arg(scripts.join("lune-tcp.luau"))
            .args([&port.to_string(), "localhost", "tls"])
            .env_remove("SSL_CERT_FILE")
            .env_remove("CURL_CA_BUNDLE");
        if supply_ca {
            command.env("SSL_CERT_FILE", ca_file.path());
            command.env("CURL_CA_BUNDLE", ca_file.path());
        }
        let result = command.output()?;
        let observed = peer.join();
        assert!(!result.status.success(), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("UnknownIssuer"),
            "{result:?}"
        );
        observed.unwrap()?;
    }

    let cli = env!("CARGO_BIN_EXE_fino");
    for supply_ca in [false, true] {
        let (port, peer) = tls_peer(&certificates.server, Some("localhost"), supply_ca)?;
        let mut command = Command::new(cli);
        command
            .arg(fixture())
            .args(["localhost", &port.to_string()])
            .env_remove("FINO_TCP_CA_FILE");
        if supply_ca {
            command.env("FINO_TCP_CA_FILE", ca_file.path());
        }
        let result = command.output()?;
        let observed = peer.join();
        assert_eq!(result.status.success(), supply_ca, "{result:?}");
        if supply_ca {
            assert_eq!(
                result.stdout,
                b"TCP TLS echoed binary data after write half-close\n"
            );
        } else {
            assert!(
                String::from_utf8_lossy(&result.stderr).contains("UnknownIssuer"),
                "{result:?}"
            );
        }
        observed.unwrap()?;
    }
    Ok(())
}
