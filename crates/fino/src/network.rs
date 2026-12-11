use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs},
    sync::{Arc, LazyLock},
    thread,
};

use rustls::pki_types::{DnsName, ServerName};
use tokio::{
    net::TcpStream,
    sync::{Semaphore, oneshot},
};

pub(crate) mod tls;

static LOOKUP_SLOTS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(8)));

type Lookup = dyn Fn(&str, u16) -> io::Result<Vec<SocketAddr>> + Send + Sync;

#[derive(Clone)]
pub(crate) struct Resolver {
    lookup: Arc<Lookup>,
    slots: Arc<Semaphore>,
}

impl Default for Resolver {
    fn default() -> Self {
        Self {
            lookup: Arc::new(|host, port| (host, port).to_socket_addrs().map(Iterator::collect)),
            slots: LOOKUP_SLOTS.clone(),
        }
    }
}

impl Resolver {
    async fn lookup(&self, host: String, port: u16) -> io::Result<Vec<SocketAddr>> {
        let permit = self
            .slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| io::Error::other("hostname lookup is unavailable"))?;
        let lookup = self.lookup.clone();
        let (send, result) = oneshot::channel();
        // The OS resolver can block past a task deadline. Keep its permit until it
        // returns, while the scoped network worker can drop the reply and close.
        thread::Builder::new()
            .name("fino-dns".into())
            .spawn(move || {
                let addresses = lookup(&host, port);
                drop(permit);
                let _ = send.send(addresses);
            })?;
        let addresses = result
            .await
            .map_err(|_| io::Error::other("hostname lookup did not return"))??;
        if addresses.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "hostname has no addresses",
            ));
        }
        Ok(addresses)
    }
}

enum Route {
    Address(SocketAddr),
    Hostname(String, u16),
}

pub(crate) struct Target {
    route: Route,
    pub(crate) server_name: ServerName<'static>,
}

pub(crate) struct ConnectError {
    pub(crate) kind: &'static str,
    pub(crate) source: io::Error,
}

impl Target {
    pub(crate) fn parse(host: &str, port: u16) -> io::Result<Self> {
        let literal = host
            .strip_prefix('[')
            .and_then(|host| host.strip_suffix(']'))
            .unwrap_or(host);
        let (route, server_name) = if let Ok(ip) = literal.parse::<IpAddr>() {
            (
                Route::Address(SocketAddr::new(ip, port)),
                ServerName::IpAddress(ip.into()),
            )
        } else {
            let localhost = host.eq_ignore_ascii_case("localhost");
            let name = DnsName::try_from(if localhost { "localhost" } else { host })
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
            let route = if localhost {
                Route::Address(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
            } else {
                Route::Hostname(host.to_owned(), port)
            };
            (route, ServerName::DnsName(name.to_owned()))
        };
        Ok(Self { route, server_name })
    }

    pub(crate) fn pin(&mut self, address: SocketAddr) {
        self.route = Route::Address(address);
    }

    pub(crate) async fn connect(
        &self,
        resolver: &Resolver,
        socket_address: impl Fn(SocketAddr) -> SocketAddr,
    ) -> Result<(TcpStream, SocketAddr), ConnectError> {
        let resolved;
        let addresses = match &self.route {
            Route::Address(address) => std::slice::from_ref(address),
            Route::Hostname(host, port) => {
                resolved = resolver
                    .lookup(host.clone(), *port)
                    .await
                    .map_err(|source| ConnectError {
                        kind: "dns",
                        source,
                    })?;
                resolved.as_slice()
            }
        };
        let mut last_error = None;
        for &address in addresses {
            let address = socket_address(address);
            match TcpStream::connect(address).await {
                Ok(stream) => return Ok((stream, address)),
                Err(error) => last_error = Some(error),
            }
        }
        Err(ConnectError {
            kind: "connect",
            source: last_error.unwrap_or_else(|| io::Error::other("no addresses to connect to")),
        })
    }
}

#[cfg(test)]
mod http_tests;
#[cfg(test)]
pub(crate) use http_tests::peer::Certificates;
#[cfg(test)]
mod tcp_tests;
