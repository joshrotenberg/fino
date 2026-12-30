use std::{
    io::{self, Read, Write},
    net::{Shutdown, TcpStream},
    sync::Arc,
};

use rustls::{ClientConfig, ClientConnection, pki_types::ServerName};

use super::{TcpError, pending};
use crate::network::tls::ClientProtocol;

pub(crate) fn custom_ca(pem: &[u8]) -> mlua::Result<Arc<ClientConfig>> {
    ClientProtocol::Raw
        .custom_ca(pem)
        .map_err(|error| TcpError::lua(error.kind, error.message))
}

// Tokio drives the handshake. After it succeeds, the scoped stream polls the
// same nonblocking socket and TLS state without retaining a worker thread.
pub(super) struct Stream {
    socket: TcpStream,
    session: ClientConnection,
    closing: bool,
}

impl Drop for Stream {
    fn drop(&mut self) {
        // The system resets a connection that is closed with input unread,
        // and discards the output it has not sent yet. A TLS 1.3 peer sends
        // session tickets after the handshake, which a script that only
        // writes never reads, so take what has arrived before the socket
        // closes. The amount is bounded: a peer that keeps sending is reset.
        let mut unread = [0; 4096];
        for _ in 0..16 {
            if !matches!(self.socket.read(&mut unread), Ok(count) if count > 0) {
                break;
            }
        }
    }
}

impl Stream {
    pub(super) async fn connect(
        socket: tokio::net::TcpStream,
        name: ServerName<'static>,
        trust: Option<&Arc<ClientConfig>>,
    ) -> Result<Self, TcpError> {
        let (socket, session) = ClientProtocol::Raw
            .connect(socket, name, trust)
            .await
            .map_err(|error| TcpError::new(error.kind, error.message))?
            .into_inner();
        Ok(Self {
            socket: socket
                .into_std()
                .map_err(|error| TcpError::new("connect", error))?,
            session,
            closing: false,
        })
    }

    pub(super) fn socket(&self) -> &TcpStream {
        &self.socket
    }

    pub(super) fn flush(&mut self) -> io::Result<()> {
        if self.session.wants_write() && self.session.write_tls(&mut self.socket)? == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        if self.session.wants_write() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(())
    }

    pub(super) fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // Handle buffered plaintext before touching the network. Bound the
        // work in a single poll even if the peer only sends TLS control records.
        for _ in 0..8 {
            match self.session.reader().read(buf) {
                Err(error) if pending(&error) => {}
                result => return result,
            }
            // A write-side failure must not mask data or EOF on the read side.
            let _ = self.flush();
            self.session.read_tls(&mut self.socket)?;
            if let Err(error) = self.session.process_new_packets() {
                let _ = self.flush();
                return Err(io::Error::new(io::ErrorKind::InvalidData, error));
            }
        }
        self.session.reader().read(buf)
    }

    pub(super) fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.flush()?;
        self.session.writer().write(buf)
    }

    pub(super) fn is_closing(&self) -> bool {
        self.closing
    }

    pub(super) fn shutdown_write(&mut self) -> io::Result<()> {
        if !self.closing {
            self.session.send_close_notify();
            self.closing = true;
        }
        self.flush()?;
        self.socket.shutdown(Shutdown::Write)
    }
}
