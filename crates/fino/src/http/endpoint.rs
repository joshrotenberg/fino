use hyper::http::uri::Authority;
use rustls::pki_types::ServerName;
use tokio::net::TcpStream;

use super::HttpError;
use crate::network::{Resolver, Target};

pub(super) struct Endpoint(Target);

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
        Target::parse(host, port)
            .map(Self)
            .map_err(|error| HttpError::lua("invalid", error))
    }

    pub(super) fn server_name(&self) -> ServerName<'static> {
        self.0.server_name.clone()
    }

    pub(super) async fn connect(&mut self, resolver: &Resolver) -> Result<TcpStream, HttpError> {
        let (socket, address) = self
            .0
            .connect(resolver, std::convert::identity)
            .await
            .map_err(|error| HttpError::new(error.kind, error.source))?;
        // Same-origin HTTP redirects keep the selected address and the original TLS identity.
        self.0.pin(address);
        Ok(socket)
    }
}
