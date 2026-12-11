use std::sync::Arc;

use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair, KeyUsagePurpose};
use rustls::{
    ServerConfig, ServerConnection, StreamOwned, SupportedProtocolVersion,
    pki_types::PrivatePkcs8KeyDer, version,
};

use super::*;

struct Certificates {
    root_pem: String,
    server: Arc<ServerConfig>,
}

impl Certificates {
    fn new(name: &str, protocol: &'static SupportedProtocolVersion) -> Self {
        let ca_key = KeyPair::generate().unwrap();
        let mut ca = CertificateParams::default();
        ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        let ca = ca.self_signed(&ca_key).unwrap();
        let leaf_key = KeyPair::generate().unwrap();
        let leaf = CertificateParams::new(vec![name.to_owned()])
            .unwrap()
            .signed_by(&leaf_key, &ca, &ca_key)
            .unwrap();
        let mut server = ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[protocol])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf.der().clone()],
            PrivatePkcs8KeyDer::from(leaf_key.serialize_der()).into(),
        )
        .unwrap();
        if name == "localhost" {
            server.alpn_protocols = vec![b"http/1.1".to_vec()];
        }
        Self {
            root_pem: ca.pem(),
            server: Arc::new(server),
        }
    }
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/https-client.luau")
}

fn endpoint(
    config: &Arc<ServerConfig>,
    hostname: &str,
    trusted: bool,
) -> io::Result<(String, JoinHandle<io::Result<()>>)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let url = format!("https://{hostname}:{port}/start");
    let sni = (hostname == "localhost").then_some("localhost");
    let alpn = (!config.alpn_protocols.is_empty()).then_some(b"http/1.1".as_slice());
    let config = config.clone();
    let server = thread::spawn(move || {
        if !trusted {
            let mut socket = accept(&listener)?;
            socket.set_nonblocking(false)?;
            socket.set_read_timeout(Some(Duration::from_secs(4)))?;
            socket.set_write_timeout(Some(Duration::from_secs(4)))?;
            let mut connection = ServerConnection::new(config).unwrap();
            let error = connection.complete_io(&mut socket).unwrap_err();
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

        for path in ["/start", "/final"] {
            let socket = accept(&listener)?;
            socket.set_nonblocking(false)?;
            socket.set_read_timeout(Some(Duration::from_secs(4)))?;
            socket.set_write_timeout(Some(Duration::from_secs(4)))?;
            let connection = ServerConnection::new(config.clone()).unwrap();
            let mut client = BufReader::new(StreamOwned::new(connection, socket));
            let mut line = String::new();
            client.read_line(&mut line)?;
            assert_eq!(line, format!("GET {path} HTTP/1.1\r\n"));
            assert_eq!(client.get_ref().conn.server_name(), sni);
            assert_eq!(client.get_ref().conn.alpn_protocol(), alpn);
            loop {
                line.clear();
                if client.read_line(&mut line)? == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                if line == "\r\n" {
                    break;
                }
            }
            let reply: &[u8] = if path == "/start" {
                b"HTTP/1.1 302 Found\r\nLocation: final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else {
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n3\r\nTLS\r\n2\r\n\0\xff\r\n0\r\n\r\n"
            };
            client.get_mut().write_all(reply)?;
        }
        Ok(())
    });
    Ok((url, server))
}

#[test]
fn cli_uses_the_supplied_ca_and_validates_the_server_name() -> io::Result<()> {
    let certificates = Certificates::new("localhost", &version::TLS13);
    let ca_file = tempfile::NamedTempFile::new()?;
    std::fs::write(ca_file.path(), &certificates.root_pem)?;
    let cli = env!("CARGO_BIN_EXE_fino");
    let fixture = fixture();
    let checked = Command::new(cli).arg("check").arg(&fixture).output()?;
    assert!(checked.status.success(), "{checked:?}");

    for (hostname, custom, trusted) in [
        ("localhost", false, false),
        ("127.0.0.1", true, false),
        ("localhost", true, true),
    ] {
        let (url, server) = endpoint(&certificates.server, hostname, trusted)?;
        let mut command = Command::new(cli);
        command
            .arg(&fixture)
            .arg(url)
            .env_remove("FINO_HTTP_CA_FILE");
        if custom {
            command.env("FINO_HTTP_CA_FILE", ca_file.path());
        }
        let output = command.output()?;
        let result = server.join();
        assert_eq!(output.status.success(), trusted, "{output:?}");
        if trusted {
            assert_eq!(output.stdout, b"TLS\0\xff\n");
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let reason = if custom {
                "certificate not valid for name"
            } else {
                "UnknownIssuer"
            };
            assert!(
                stderr.contains("@fino/http: tls:") && stderr.contains(reason),
                "{output:?}"
            );
        }
        result.unwrap()?;
    }
    Ok(())
}

#[test]
fn cli_reports_the_path_of_a_missing_or_invalid_ca_bundle() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let invalid = directory.path().join("invalid.pem");
    std::fs::write(&invalid, "not a certificate")?;
    for path in [directory.path().join("missing.pem"), invalid] {
        let output = Command::new(env!("CARGO_BIN_EXE_fino"))
            .arg(fixture())
            .arg("https://localhost:1/")
            .env("FINO_HTTP_CA_FILE", &path)
            .output()?;
        assert!(!output.status.success(), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("FINO_HTTP_CA_FILE"), "{stderr}");
        assert!(
            stderr.contains(path.file_name().unwrap().to_str().unwrap()),
            "{stderr}"
        );
    }
    Ok(())
}

#[test]
fn embedded_hosts_validate_ip_sans_and_reject_malformed_ca_bundles() -> mlua::Result<()> {
    let certificates = Certificates::new("127.0.0.1", &version::TLS12);
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let output = Rc::new(RefCell::new(Vec::new()));
    let observed = Rc::clone(&output);
    lua.globals().raw_set(
        "print",
        lua.create_function(move |_, value: mlua::LuaString| {
            observed.borrow_mut().extend_from_slice(&value.as_bytes());
            Ok(())
        })?,
    )?;
    let malformed = "-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n";
    let mixed = format!("{}{malformed}", certificates.root_pem);
    for pem in [b"".as_slice(), malformed.as_bytes(), mixed.as_bytes()] {
        let error = fino::install_http_with_ca(&lua, &ctx, pem).unwrap_err();
        assert_eq!(
            error.downcast_ref::<HttpError>().unwrap().kind,
            "tls_config"
        );
        assert!(ctx.raw_get::<mlua::Value>("http")?.is_nil());
    }

    let Entry::Script(script) = fino::load_entry(&lua, &fixture())? else {
        panic!("expected HTTPS client script");
    };
    fino::install_http(&lua, &ctx)?;
    let (url, server) = endpoint(&certificates.server, "127.0.0.1", false)?;
    let refused = script
        .call::<()>((&ctx, lua.create_sequence_from([url])?))
        .unwrap_err();
    let failure = refused
        .downcast_ref::<HttpError>()
        .expect("typed TLS error");
    assert_eq!(failure.kind, "tls");
    assert!(failure.to_string().contains("UnknownIssuer"));
    server.join().unwrap()?;

    fino::install_http_with_ca(&lua, &ctx, certificates.root_pem.as_bytes())?;
    let (url, server) = endpoint(&certificates.server, "127.0.0.1", true)?;
    let result = script.call::<()>((ctx, lua.create_sequence_from([url])?));
    let served = server.join();
    result?;
    served.unwrap()?;
    assert_eq!(*output.borrow(), b"TLS\0\xff");
    Ok(())
}

#[test]
fn the_scope_deadline_closes_a_stalled_tls_handshake() -> mlua::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let url = format!("https://localhost:{}/", listener.local_addr()?.port());
    let peer = thread::spawn(move || -> io::Result<()> {
        let mut client = accept(&listener)?;
        client.set_nonblocking(false)?;
        client.set_read_timeout(Some(Duration::from_secs(3)))?;
        // A TLS ClientHello arrived, then the client closed without receiving any handshake data.
        let mut bytes = Vec::new();
        client.read_to_end(&mut bytes)?;
        assert_eq!(bytes.first(), Some(&22));
        Ok(())
    });

    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    fino::install_http(&lua, &ctx)?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx, url = ...
local task = require("@fino/task")
task.with_timeout(ctx, 0.8, function()
    task.scope(ctx, function(scope)
        require("@fino/http").request(ctx, scope, url)
    end)
end)
"#,
    )?;
    let reason = script.call::<()>((ctx, url)).unwrap_err();
    let observed = peer.join();
    assert!(
        reason.to_string().contains("evaluation deadline exceeded"),
        "{reason}"
    );
    observed.unwrap()?;
    Ok(())
}
