use std::sync::{Arc, OnceLock};

use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, ServerName, pem::PemObject},
};
use tokio::net::TcpStream;
use tokio_rustls::{TlsConnector, client::TlsStream};

#[derive(Clone, Debug)]
pub(crate) struct TlsError {
    pub(crate) kind: &'static str,
    pub(crate) message: String,
}

impl TlsError {
    fn config(error: impl std::fmt::Display) -> Self {
        Self {
            kind: "tls_config",
            message: error.to_string(),
        }
    }
}

pub(crate) enum ClientProtocol {
    Http1,
    Raw,
}

impl ClientProtocol {
    fn config(&self, roots: RootCertStore) -> Result<Arc<ClientConfig>, TlsError> {
        let mut config = ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(TlsError::config)?
        .with_root_certificates(roots)
        .with_no_client_auth();
        if matches!(self, Self::Http1) {
            config.alpn_protocols = vec![b"http/1.1".to_vec()];
        }
        Ok(Arc::new(config))
    }

    pub(crate) fn custom_ca(&self, pem: &[u8]) -> Result<Arc<ClientConfig>, TlsError> {
        let mut roots = RootCertStore::empty();
        for certificate in CertificateDer::pem_slice_iter(pem) {
            let certificate = certificate.map_err(TlsError::config)?;
            roots.add(certificate).map_err(TlsError::config)?;
        }
        if roots.is_empty() {
            return Err(TlsError::config(
                "the PEM CA bundle contains no certificates",
            ));
        }
        self.config(roots)
    }

    fn trust(&self, custom: Option<&Arc<ClientConfig>>) -> Result<Arc<ClientConfig>, TlsError> {
        if let Some(config) = custom {
            return Ok(config.clone());
        }
        static HTTP: OnceLock<Result<Arc<ClientConfig>, TlsError>> = OnceLock::new();
        static RAW: OnceLock<Result<Arc<ClientConfig>, TlsError>> = OnceLock::new();
        let bundled = match self {
            Self::Http1 => &HTTP,
            Self::Raw => &RAW,
        };
        bundled
            .get_or_init(|| self.config(webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect()))
            .clone()
    }

    pub(crate) async fn connect(
        &self,
        socket: TcpStream,
        name: ServerName<'static>,
        custom: Option<&Arc<ClientConfig>>,
    ) -> Result<TlsStream<TcpStream>, TlsError> {
        TlsConnector::from(self.trust(custom)?)
            .connect(name, socket)
            .await
            .map_err(|error| TlsError {
                kind: "tls",
                message: error.to_string(),
            })
    }
}
