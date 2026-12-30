use std::{
    fmt,
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    rc::Rc,
    sync::{Arc, Mutex},
};

use mlua::{AnyUserData, Error, Lua, LuaString, Table, Value};
use rustls::ClientConfig;
use socket2::SockRef;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};

use crate::{
    InterruptHandle,
    network::{Resolver, Target},
    task_resources::{Registration, ResourceOwner},
    task_worker::WorkerSlot,
};

#[cfg(test)]
mod tests;
mod tls;
pub(crate) use tls::custom_ca;

const CHUNK: usize = 16 * 1024;
const SOCKET_LIMIT: usize = 32;

/// A failure in the standard TCP provider.
#[derive(Clone, Debug)]
pub struct TcpError {
    pub kind: &'static str,
    message: String,
}

impl TcpError {
    fn new(kind: &'static str, error: impl fmt::Display) -> Self {
        Self {
            kind,
            message: error.to_string(),
        }
    }

    fn lua(kind: &'static str, error: impl fmt::Display) -> Error {
        Error::external(Self::new(kind, error))
    }
}

impl fmt::Display for TcpError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "@fino/tcp: {}: {}", self.kind, self.message)
    }
}

impl std::error::Error for TcpError {}

struct Socket<T> {
    value: T,
    permit: OwnedSemaphorePermit,
}

enum Transport {
    Plain(TcpStream),
    Tls(Box<tls::Stream>),
}

struct Connected {
    stream: Transport,
    local: SocketAddr,
    remote: SocketAddr,
    write_closed: bool,
}

struct OwnedSocket<T> {
    value: T,
    _permit: OwnedSemaphorePermit,
    _registration: Registration,
}

enum SocketState<T> {
    Open(OwnedSocket<T>),
    Closed,
    ReadFailed(TcpError),
}

type Handle<T> = Arc<Mutex<SocketState<T>>>;
type DialResult = Result<Socket<Connected>, TcpError>;

struct Dial {
    ready: Arc<Mutex<Option<oneshot::Receiver<DialResult>>>>,
    worker: WorkerSlot,
    registration: Mutex<Option<Registration>>,
}

impl Dial {
    fn close(&self) -> mlua::Result<()> {
        self.ready.lock().unwrap().take();
        let result = self.worker.close();
        self.registration.lock().unwrap().take();
        result
    }
}

impl Drop for Dial {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

fn reserve(slots: &Arc<Semaphore>) -> mlua::Result<OwnedSemaphorePermit> {
    slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| TcpError::lua("busy", "too many open TCP streams or listeners"))
}

fn owned<T: Send + 'static>(
    owner: &ResourceOwner,
    value: T,
    permit: OwnedSemaphorePermit,
) -> mlua::Result<Handle<T>> {
    let handle: Handle<T> = Arc::new(Mutex::new(SocketState::Closed));
    let cleanup = Arc::downgrade(&handle);
    let registration = owner.track(move || {
        if let Some(handle) = cleanup.upgrade() {
            *handle.lock().unwrap() = SocketState::Closed;
        }
        Ok(())
    })?;
    *handle.lock().unwrap() = SocketState::Open(OwnedSocket {
        value,
        _permit: permit,
        _registration: registration,
    });
    Ok(handle)
}

fn install_close<T: Send + 'static>(
    lua: &Lua,
    table: &Table,
    handle: Handle<T>,
) -> mlua::Result<()> {
    table.raw_set(
        "close",
        lua.create_function(move |_, ()| {
            *handle.lock().unwrap() = SocketState::Closed;
            Ok(())
        })?,
    )
}

fn port(value: Value, allow_zero: bool) -> mlua::Result<u16> {
    match value {
        Value::Nil if allow_zero => Ok(0),
        Value::Integer(port) if (i64::from(!allow_zero)..=65535).contains(&port) => Ok(port as u16),
        _ => Err(TcpError::lua(
            "invalid",
            if allow_zero {
                "listen port must be an integer between 0 and 65535"
            } else {
                "connect port must be an integer between 1 and 65535"
            },
        )),
    }
}

fn ttl(value: Value) -> mlua::Result<Option<u8>> {
    match value {
        Value::Nil => Ok(None),
        Value::Integer(value) if (1..=255).contains(&value) => Ok(Some(value as u8)),
        Value::Number(value) if value.fract() == 0.0 && (1.0..=255.0).contains(&value) => {
            Ok(Some(value as u8))
        }
        _ => Err(TcpError::lua(
            "invalid",
            "TCP TTL must be an integer between 1 and 255",
        )),
    }
}

fn endpoint(host: Value, remote_port: Value) -> mlua::Result<Target> {
    let invalid = || TcpError::lua("invalid", "TCP host must be a hostname or numeric address");
    let Value::String(host) = host else {
        return Err(invalid());
    };
    let host = host.to_str().map_err(|_| invalid())?;
    Target::parse(&host, port(remote_port, false)?).map_err(|error| TcpError::lua("invalid", error))
}

fn address(lua: &Lua, address: SocketAddr) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    table.raw_set("ip", address.ip().to_string())?;
    table.raw_set("port", address.port())?;
    table.set_readonly(true);
    Ok(table)
}

fn pending(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

fn stream_table(
    lua: &Lua,
    owner: &ResourceOwner,
    socket: Socket<Connected>,
) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    table.raw_set("local_address", address(lua, socket.value.local)?)?;
    table.raw_set("remote_address", address(lua, socket.value.remote)?)?;
    let encrypted = matches!(socket.value.stream, Transport::Tls(_));
    let handle = owned(owner, socket.value, socket.permit)?;

    let read = handle.clone();
    let mut buffer = vec![0; CHUNK];
    table.raw_set(
        "try_read",
        lua.create_function_mut(move |lua, size: Value| {
            let size = match size {
                Value::Nil => CHUNK,
                Value::Integer(size) if (1..=CHUNK as i64).contains(&size) => size as usize,
                _ => {
                    return Err(TcpError::lua(
                        "invalid",
                        "read size must be an integer between 1 and 16384",
                    ));
                }
            };
            let mut slot = read.lock().unwrap();
            let socket = match &mut *slot {
                SocketState::Open(socket) => socket,
                SocketState::Closed => return lua.create_string("").map(Some),
                SocketState::ReadFailed(error) => return Err(Error::external(error.clone())),
            };
            let buf = &mut buffer[..size];
            let result = match &mut socket.value.stream {
                Transport::Plain(stream) => stream.read(buf),
                Transport::Tls(stream) => stream.read(buf),
            };
            match result {
                Ok(count) => lua.create_string(&buffer[..count]).map(Some),
                Err(error) if pending(&error) => Ok(None),
                Err(error) => {
                    let error = TcpError::new("read", error);
                    if encrypted {
                        *slot = SocketState::ReadFailed(error.clone());
                    }
                    Err(Error::external(error))
                }
            }
        })?,
    )?;

    let write = handle.clone();
    table.raw_set(
        "try_write",
        lua.create_function(move |_, (data, offset): (LuaString, usize)| {
            let bytes = data.as_bytes();
            let data = bytes
                .get(offset..)
                .ok_or_else(|| TcpError::lua("invalid", "TCP write offset is out of range"))?;
            let mut slot = write.lock().unwrap();
            let SocketState::Open(socket) = &mut *slot else {
                return Err(TcpError::lua("closed", "TCP stream is closed"));
            };
            if socket.value.write_closed
                || matches!(&socket.value.stream, Transport::Tls(stream) if stream.is_closing())
            {
                return Err(TcpError::lua("closed", "TCP write side is closed"));
            }
            if data.is_empty() {
                return Ok(Some(0));
            }
            let chunk = &data[..data.len().min(CHUNK)];
            let result = match &mut socket.value.stream {
                Transport::Plain(stream) => stream.write(chunk),
                Transport::Tls(stream) => stream.write(chunk),
            };
            let result = result.and_then(|count| {
                if count == 0 {
                    Err(io::ErrorKind::WriteZero.into())
                } else {
                    Ok(count)
                }
            });
            match result {
                Ok(count) => Ok(Some(count)),
                Err(error) if pending(&error) => Ok(None),
                Err(error) => Err(TcpError::lua("write", error)),
            }
        })?,
    )?;

    if encrypted {
        let flush = handle.clone();
        table.raw_set(
            "try_flush",
            lua.create_function(move |_, ()| {
                let mut slot = flush.lock().unwrap();
                let SocketState::Open(socket) = &mut *slot else {
                    return Err(TcpError::lua("closed", "TCP stream is closed"));
                };
                let Transport::Tls(stream) = &mut socket.value.stream else {
                    unreachable!("only TLS streams expose try_flush");
                };
                match stream.flush() {
                    Ok(()) => Ok(true),
                    Err(error) if pending(&error) => Ok(false),
                    Err(error) => Err(TcpError::lua("write", error)),
                }
            })?,
        )?;
    }

    let shutdown = handle.clone();
    table.raw_set(
        "shutdown_write",
        lua.create_function(move |_, ()| {
            let mut slot = shutdown.lock().unwrap();
            let SocketState::Open(socket) = &mut *slot else {
                return Err(TcpError::lua("closed", "TCP stream is closed"));
            };
            if socket.value.write_closed {
                return Ok(true);
            }
            let result = match &mut socket.value.stream {
                Transport::Plain(stream) => stream.shutdown(Shutdown::Write),
                Transport::Tls(stream) => stream.shutdown_write(),
            };
            match result {
                Ok(()) => {
                    socket.value.write_closed = true;
                    Ok(true)
                }
                Err(error) if pending(&error) => Ok(false),
                Err(error) => Err(TcpError::lua("shutdown", error)),
            }
        })?,
    )?;
    install_close(lua, &table, handle)?;
    table.set_readonly(true);
    Ok(table)
}

async fn open_stream(
    target: Target,
    resolver: &Resolver,
    trust: Option<&Arc<ClientConfig>>,
    encrypted: bool,
    ttl: Option<u8>,
) -> Result<Connected, TcpError> {
    let socket_address = |address| {
        // On some platforms an IPv6 socket cannot set IP_TTL even when it
        // connects to IPv4. Use an IPv4 socket for mapped addresses with TTL.
        if ttl.is_some()
            && let SocketAddr::V6(address) = address
            && let Some(ip) = address.ip().to_ipv4_mapped()
        {
            return SocketAddr::from((ip, address.port()));
        }
        address
    };
    let (socket, remote) = target
        .connect(resolver, socket_address)
        .await
        .map_err(|error| TcpError::new(error.kind, error.source))?;
    if let Some(ttl) = ttl {
        let handle = SockRef::from(&socket);
        let result = if remote.is_ipv4() {
            handle.set_ttl_v4(ttl.into())
        } else {
            handle.set_unicast_hops_v6(ttl.into())
        };
        result.map_err(|error| TcpError::new("socket_option", error))?;
    }
    let failure = |error| TcpError::new("connect", error);
    let local = socket.local_addr().map_err(failure)?;
    let stream = if encrypted {
        let stream = tls::Stream::connect(socket, target.server_name, trust).await?;
        Transport::Tls(Box::new(stream))
    } else {
        Transport::Plain(socket.into_std().map_err(failure)?)
    };
    Ok(Connected {
        stream,
        local,
        remote,
        write_closed: false,
    })
}

fn connect(
    lua: &Lua,
    slots: &Arc<Semaphore>,
    resolver: Resolver,
    trust: Option<Arc<ClientConfig>>,
    (owner, host, port, encrypted, hop_limit): (AnyUserData, Value, Value, Value, Value),
) -> mlua::Result<Table> {
    let target = endpoint(host, port)?;
    let ttl = ttl(hop_limit)?;
    let encrypted = match encrypted {
        Value::Nil | Value::Boolean(false) => false,
        Value::Boolean(true) => true,
        _ => return Err(TcpError::lua("invalid", "TLS option must be a boolean")),
    };
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let permit = reserve(slots)?;
    let worker = WorkerSlot::new("fino-tcp", |error| TcpError::lua("runtime", error));
    let (send, ready) = oneshot::channel::<DialResult>();
    let ready = Arc::new(Mutex::new(Some(ready)));
    let drop_ready = ready.clone();
    let stop_worker = worker.clone();
    let registration = owner.track(move || {
        drop_ready.lock().unwrap().take();
        stop_worker.close()
    })?;
    let dial = Rc::new(Dial {
        ready,
        worker: worker.clone(),
        registration: Mutex::new(Some(registration)),
    });
    let table = lua.create_table()?;
    let finished = dial.clone();
    table.raw_set(
        "poll_connect",
        lua.create_function(move |lua, ()| {
            let mut slot = finished.ready.lock().unwrap();
            let receiver = slot
                .as_mut()
                .ok_or_else(|| TcpError::lua("closed", "TCP connection was already consumed"))?;
            let result = match receiver.try_recv() {
                Ok(result) => result.map_err(Error::external),
                Err(oneshot::error::TryRecvError::Empty) => return Ok(None),
                Err(oneshot::error::TryRecvError::Closed) => {
                    Err(TcpError::lua("closed", "TCP connection did not finish"))
                }
            };
            slot.take();
            drop(slot);
            finished.close()?;
            stream_table(lua, &owner, result?).map(Some)
        })?,
    )?;
    table.raw_set("close", lua.create_function(move |_, ()| dial.close())?)?;
    table.set_readonly(true);
    InterruptHandle::check_active()?;
    worker.start((), async move {
        let result = open_stream(target, &resolver, trust.as_ref(), encrypted, ttl)
            .await
            .map(|value| Socket { value, permit });
        let _ = send.send(result);
    })?;
    Ok(table)
}

fn listen(
    lua: &Lua,
    slots: &Arc<Semaphore>,
    (owner, requested_port): (AnyUserData, Value),
) -> mlua::Result<Table> {
    let port = port(requested_port, true)?;
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let permit = reserve(slots)?;
    InterruptHandle::check_active()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .map_err(|error| TcpError::lua("listen", error))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| TcpError::lua("listen", error))?;
    let local = listener
        .local_addr()
        .map_err(|error| TcpError::lua("listen", error))?;
    let handle = owned(&owner, listener, permit)?;
    let table = lua.create_table()?;
    table.raw_set("address", address(lua, local)?)?;
    let accept = handle.clone();
    let slots = slots.clone();
    table.raw_set(
        "poll_accept",
        lua.create_function(move |lua, ()| {
            let slot = accept.lock().unwrap();
            let SocketState::Open(listener) = &*slot else {
                return Err(TcpError::lua("closed", "TCP listener is closed"));
            };
            let Ok(permit) = slots.clone().try_acquire_owned() else {
                return Ok(None);
            };
            let (stream, remote) = match listener.value.accept() {
                Ok(pair) => pair,
                Err(error)
                    if pending(&error) || error.kind() == io::ErrorKind::ConnectionAborted =>
                {
                    return Ok(None);
                }
                Err(error) => return Err(TcpError::lua("accept", error)),
            };
            drop(slot);
            stream
                .set_nonblocking(true)
                .map_err(|error| TcpError::lua("accept", error))?;
            stream_table(
                lua,
                &owner,
                Socket {
                    value: Connected {
                        stream: Transport::Plain(stream),
                        local,
                        remote,
                        write_closed: false,
                    },
                    permit,
                },
            )
            .map(Some)
        })?,
    )?;
    install_close(lua, &table, handle)?;
    table.set_readonly(true);
    Ok(table)
}

pub(crate) fn module(lua: &Lua, trust: Option<Arc<ClientConfig>>) -> mlua::Result<Table> {
    module_with_resolver(lua, trust, Resolver::default())
}

pub(crate) fn module_with_resolver(
    lua: &Lua,
    trust: Option<Arc<ClientConfig>>,
    resolver: Resolver,
) -> mlua::Result<Table> {
    let slots = Arc::new(Semaphore::new(SOCKET_LIMIT));
    let provider = lua.create_table()?;
    let clients = slots.clone();
    provider.raw_set(
        "connect",
        lua.create_function(move |lua, args| {
            connect(lua, &clients, resolver.clone(), trust.clone(), args)
        })?,
    )?;
    provider.raw_set(
        "listen",
        lua.create_function(move |lua, args| listen(lua, &slots, args))?,
    )?;
    provider.set_readonly(true);
    Ok(provider)
}
