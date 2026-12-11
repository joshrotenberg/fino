use std::sync::{Arc, OnceLock};

use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, ServerName, pem::PemObject},
};
use tokio::net::TcpStream;
use tokio_rustls::{TlsConnector, client::TlsStream};

use super::HttpError;

fn client_config(roots: RootCertStore) -> Result<Arc<ClientConfig>, HttpError> {
    let mut config = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|error| HttpError::new("tls_config", error))?
    .with_root_certificates(roots)
    .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

pub(crate) fn custom_ca(pem: &[u8]) -> Result<Arc<ClientConfig>, HttpError> {
    let mut roots = RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(pem) {
        let certificate = certificate.map_err(|error| HttpError::new("tls_config", error))?;
        roots
            .add(certificate)
            .map_err(|error| HttpError::new("tls_config", error))?;
    }
    if roots.is_empty() {
        return Err(HttpError::new(
            "tls_config",
            "the PEM CA bundle contains no certificates",
        ));
    }
    client_config(roots)
}

fn trust(custom: Option<&Arc<ClientConfig>>) -> Result<Arc<ClientConfig>, HttpError> {
    if let Some(config) = custom {
        return Ok(config.clone());
    }
    static BUNDLED: OnceLock<Result<Arc<ClientConfig>, HttpError>> = OnceLock::new();
    BUNDLED
        .get_or_init(|| client_config(webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect()))
        .clone()
}

pub(super) async fn connect(
    socket: TcpStream,
    name: ServerName<'static>,
    custom: Option<&Arc<ClientConfig>>,
) -> Result<TlsStream<TcpStream>, HttpError> {
    TlsConnector::from(trust(custom)?)
        .connect(name, socket)
        .await
        .map_err(|error| HttpError::new("tls", error))
}
