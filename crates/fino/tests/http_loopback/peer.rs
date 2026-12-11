use std::{
    io::{self, BufRead, BufReader, Write},
    net::{IpAddr, Ipv4Addr, TcpListener, TcpStream},
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair, KeyUsagePurpose};
use rustls::{
    ServerConfig, ServerConnection, StreamOwned, SupportedProtocolVersion,
    pki_types::PrivatePkcs8KeyDer,
};

pub(crate) fn accept(listener: &TcpListener) -> io::Result<TcpStream> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match listener.accept() {
            Ok((socket, _)) => return Ok(socket),
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => return Err(error),
        }
    }
}

pub(crate) struct Certificates {
    pub(crate) root_pem: String,
    pub(crate) server: Arc<ServerConfig>,
}

impl Certificates {
    pub(crate) fn new(name: &str, protocol: &'static SupportedProtocolVersion) -> Self {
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

pub(crate) fn tls_endpoint(
    config: &Arc<ServerConfig>,
    hostname: &str,
    trusted: bool,
) -> io::Result<(String, JoinHandle<io::Result<()>>)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let url = format!("https://{hostname}:{port}/start");
    let sni = hostname
        .parse::<IpAddr>()
        .is_err()
        .then(|| hostname.trim_end_matches('.').to_owned());
    let authority = format!("{hostname}:{port}");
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
            assert_eq!(client.get_ref().conn.server_name(), sni.as_deref());
            assert_eq!(client.get_ref().conn.alpn_protocol(), alpn);
            let mut host = None;
            loop {
                line.clear();
                if client.read_line(&mut line)? == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("host")
                {
                    host = Some(value.trim().to_owned());
                }
            }
            assert_eq!(host.as_deref(), Some(authority.as_str()));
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
