use std::sync::Arc;

use rustls::{ClientConfig, pki_types::ServerName};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

use super::HttpError;
use crate::network::tls::ClientProtocol;

pub(crate) fn custom_ca(pem: &[u8]) -> Result<Arc<ClientConfig>, HttpError> {
    ClientProtocol::Http1
        .custom_ca(pem)
        .map_err(|error| HttpError::new(error.kind, error.message))
}

pub(super) async fn connect(
    socket: TcpStream,
    name: ServerName<'static>,
    custom: Option<&Arc<ClientConfig>>,
) -> Result<TlsStream<TcpStream>, HttpError> {
    ClientProtocol::Http1
        .connect(socket, name, custom)
        .await
        .map_err(|error| HttpError::new(error.kind, error.message))
}
