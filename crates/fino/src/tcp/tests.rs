use std::{net::Ipv6Addr, time::Duration};

use rustls::version;
use tokio::{net::TcpListener, time::timeout};
use tokio_rustls::TlsAcceptor;

use super::*;
use crate::network::Certificates;

fn socket(stream: &Connected) -> &TcpStream {
    match &stream.stream {
        Transport::Plain(socket) => socket,
        Transport::Tls(stream) => stream.socket(),
    }
}

#[tokio::test]
async fn outgoing_ipv4_socket_uses_the_default_or_requested_ttl()
-> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    let resolver = Resolver::default();

    let baseline = tokio::net::TcpStream::connect(listener.local_addr()?).await?;
    let default = SockRef::from(&baseline).ttl_v4()?;
    let (peer, _) = listener.accept().await?;
    drop((baseline, peer));

    for (host, ttl, expected) in [
        ("127.0.0.1", None, default),
        ("127.0.0.1", Some(1), 1),
        ("127.0.0.1", Some(255), 255),
        ("::ffff:127.0.0.1", Some(37), 37),
    ] {
        let connected = timeout(
            Duration::from_secs(3),
            open_stream(Target::parse(host, port)?, &resolver, None, false, ttl),
        )
        .await??;
        assert!(connected.local.is_ipv4() && connected.remote.is_ipv4());
        assert_eq!(SockRef::from(socket(&connected)).ttl_v4()?, expected);
        let (peer, _) = listener.accept().await?;
        drop(peer);
    }
    Ok(())
}

#[tokio::test]
async fn outgoing_ipv6_socket_uses_the_requested_unicast_hop_limit()
-> Result<(), Box<dyn std::error::Error>> {
    let listener = match TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).await {
        Ok(listener) => listener,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::AddrNotAvailable | io::ErrorKind::Unsupported
            ) =>
        {
            eprintln!("IPv6 loopback is unavailable: {error}");
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    let target = Target::parse("::1", listener.local_addr()?.port())?;
    let resolver = Resolver::default();
    let connected = timeout(
        Duration::from_secs(3),
        open_stream(target, &resolver, None, false, Some(37)),
    )
    .await??;
    assert_eq!(SockRef::from(socket(&connected)).unicast_hops_v6()?, 37);
    let (peer, _) = listener.accept().await?;
    drop(peer);
    Ok(())
}

#[tokio::test]
async fn verified_tls_keeps_ttl_and_the_requested_certificate_identity()
-> Result<(), Box<dyn std::error::Error>> {
    let resolver = Resolver::default();
    for host in ["localhost", "::ffff:127.0.0.1"] {
        let certificates = Certificates::new(host, &version::TLS13);
        let trust = custom_ca(certificates.root_pem.as_bytes())?;
        let acceptor = TlsAcceptor::from(certificates.server);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let target = Target::parse(host, listener.local_addr()?.port())?;
        let peer = async {
            let (socket, _) = listener.accept().await?;
            acceptor.accept(socket).await
        };

        let (connected, accepted) = timeout(Duration::from_secs(4), async {
            tokio::join!(
                open_stream(target, &resolver, Some(&trust), true, Some(37)),
                peer
            )
        })
        .await?;
        let connected = connected?;
        let _peer = accepted?;
        assert!(matches!(connected.stream, Transport::Tls(_)));
        assert!(connected.local.is_ipv4() && connected.remote.is_ipv4());
        assert_eq!(SockRef::from(socket(&connected)).ttl_v4()?, 37);
    }
    Ok(())
}
