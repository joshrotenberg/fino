use std::{
    io,
    net::{SocketAddr, ToSocketAddrs},
    sync::{Arc, LazyLock},
    thread,
};

use tokio::sync::{Semaphore, oneshot};

use super::HttpError;

static LOOKUP_SLOTS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(8)));

type Lookup = dyn Fn(&str, u16) -> io::Result<Vec<SocketAddr>> + Send + Sync;

#[derive(Clone)]
pub(super) struct Resolver {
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
    pub(super) async fn lookup(
        &self,
        host: String,
        port: u16,
    ) -> Result<Vec<SocketAddr>, HttpError> {
        let permit = self
            .slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| HttpError::new("dns", "hostname lookup is unavailable"))?;
        let lookup = self.lookup.clone();
        let (send, result) = oneshot::channel();
        // The OS resolver can block past a task deadline. Keep its permit until it
        // returns, while the scoped HTTP worker can drop the reply and close.
        thread::Builder::new()
            .name("fino-dns".into())
            .spawn(move || {
                let addresses = lookup(&host, port);
                drop(permit);
                let _ = send.send(addresses);
            })
            .map_err(|error| HttpError::new("dns", error))?;
        let addresses = result
            .await
            .map_err(|_| HttpError::new("dns", "hostname lookup did not return"))?
            .map_err(|error| HttpError::new("dns", error))?;
        if addresses.is_empty() {
            return Err(HttpError::new("dns", "hostname has no addresses"));
        }
        Ok(addresses)
    }
}

#[cfg(test)]
mod tests;
