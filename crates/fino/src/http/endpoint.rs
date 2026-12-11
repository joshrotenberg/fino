use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use hyper::http::uri::Authority;
use rustls::pki_types::{DnsName, ServerName};
use tokio::net::TcpStream;

use super::{HttpError, resolve::Resolver};

enum Target {
    Address(SocketAddr),
    Name(String, u16),
}

pub(super) struct Endpoint {
    target: Target,
    pub(super) server_name: ServerName<'static>,
}

impl Endpoint {
    pub(super) fn parse(authority: &Authority, default_port: u16) -> mlua::Result<Self> {
        let host = authority.host();
        let explicit = authority.port_u16();
        let port = explicit.unwrap_or(default_port);
        if port == 0 || (explicit.is_none() && authority.as_str().len() != host.len()) {
            return Err(HttpError::lua(
                "invalid",
                "URL port must be between 1 and 65535",
            ));
        }
        let (target, server_name) = if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>()
        {
            (
                Target::Address(SocketAddr::new(ip, port)),
                ServerName::IpAddress(ip.into()),
            )
        } else {
            let localhost = host.eq_ignore_ascii_case("localhost");
            let name = DnsName::try_from(if localhost { "localhost" } else { host })
                .map_err(|error| HttpError::lua("invalid", error))?;
            let target = if localhost {
                Target::Address(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
            } else {
                Target::Name(host.to_owned(), port)
            };
            (target, ServerName::DnsName(name.to_owned()))
        };
        Ok(Self {
            target,
            server_name,
        })
    }

    pub(super) async fn connect(&mut self, resolver: &Resolver) -> Result<TcpStream, HttpError> {
        let connect_error = |error| HttpError::new("connect", error);
        match &self.target {
            Target::Address(address) => TcpStream::connect(*address).await.map_err(connect_error),
            Target::Name(host, port) => {
                let addresses = resolver.lookup(host.clone(), *port).await?;
                let socket = TcpStream::connect(addresses.as_slice())
                    .await
                    .map_err(connect_error)?;
                // An HTTP redirect can reuse this address and the original authority.
                self.target = Target::Address(socket.peer_addr().map_err(connect_error)?);
                Ok(socket)
            }
        }
    }
}
