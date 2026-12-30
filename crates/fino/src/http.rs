use std::{
    fmt,
    net::{Ipv4Addr, TcpListener},
    sync::Arc,
};

use hyper::{
    HeaderMap,
    header::{self, HeaderName, HeaderValue},
};
use mlua::{Error, Lua, LuaString, Table, Value};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::{network::Resolver, task_resources::ResourceOwner, task_worker::WorkerSlot};

mod client;
mod endpoint;
pub(crate) mod server;
pub(crate) mod sse;
pub(crate) mod tls;
mod websocket;

const CHUNK: usize = 16 * 1024;
const BODY_QUEUE: usize = 4;
const REQUEST_LIMIT: usize = 1024 * 1024;
const WORKER_LIMIT: usize = 32;

/// A failure in the standard HTTP provider.
#[derive(Clone, Debug)]
pub struct HttpError {
    pub kind: &'static str,
    message: String,
}

impl HttpError {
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

impl fmt::Display for HttpError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "@fino/http: {}: {}", self.kind, self.message)
    }
}

impl std::error::Error for HttpError {}

fn worker_permit(slots: &Arc<Semaphore>) -> mlua::Result<OwnedSemaphorePermit> {
    slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| HttpError::lua("busy", "too many active HTTP requests or listeners"))
}

fn worker(owner: &ResourceOwner) -> mlua::Result<WorkerSlot> {
    WorkerSlot::owned(owner, "fino-http", |error| HttpError::lua("runtime", error))
}

fn bytes(value: Value, label: &'static str) -> mlua::Result<LuaString> {
    match value {
        Value::String(string) => Ok(string),
        _ => Err(HttpError::lua(
            "invalid",
            format!("{label} must be a string"),
        )),
    }
}

fn headers(value: Value) -> mlua::Result<HeaderMap> {
    if value.is_nil() {
        return Ok(HeaderMap::new());
    }
    let Value::Table(rows) = value else {
        return Err(HttpError::lua("invalid", "headers must be a dense array"));
    };
    let length = rows.raw_len();
    let mut count = 0;
    for row in rows.pairs::<Value, Value>() {
        let (key, _) = row?;
        if !matches!(key, Value::Integer(key) if (1..=length as i64).contains(&key)) {
            return Err(HttpError::lua("invalid", "headers must be a dense array"));
        }
        count += 1;
    }
    if count != length {
        return Err(HttpError::lua("invalid", "headers must be a dense array"));
    }
    let mut headers = HeaderMap::new();
    for index in 1..=length {
        let Value::Table(row) = rows.raw_get::<Value>(index)? else {
            return Err(HttpError::lua(
                "invalid",
                "header must have a name and a value",
            ));
        };
        let name = bytes(row.raw_get("name")?, "header name")?;
        let name = HeaderName::from_bytes(&name.as_bytes())
            .map_err(|error| HttpError::lua("invalid", error))?;
        if matches!(
            name,
            header::HOST
                | header::CONNECTION
                | header::CONTENT_LENGTH
                | header::TRANSFER_ENCODING
                | header::UPGRADE
                | header::TRAILER
        ) {
            return Err(HttpError::lua(
                "invalid",
                format!("the transport supplies {name}"),
            ));
        }
        let value = bytes(row.raw_get("value")?, "header value")?;
        let value = HeaderValue::from_bytes(&value.as_bytes())
            .map_err(|error| HttpError::lua("invalid", error))?;
        headers
            .try_append(name, value)
            .map_err(|error| HttpError::lua("invalid", error))?;
    }
    Ok(headers)
}

fn header_table(lua: &Lua, headers: &HeaderMap) -> mlua::Result<Table> {
    let result = lua.create_table_with_capacity(headers.len(), 0)?;
    for (index, (name, value)) in headers.iter().enumerate() {
        let row = lua.create_table()?;
        row.raw_set("name", name.as_str())?;
        row.raw_set("value", lua.create_string(value.as_bytes())?)?;
        result.raw_set(index + 1, row)?;
    }
    Ok(result)
}

fn listen_port(port: Value) -> mlua::Result<u16> {
    match port {
        Value::Nil => Ok(0),
        Value::Integer(port) if (0..=65535).contains(&port) => Ok(port as u16),
        _ => Err(HttpError::lua(
            "invalid",
            "listen port must be an integer between 0 and 65535",
        )),
    }
}

// Peers the system holds for a listener that has not accepted them yet. The
// standard library asks for 128, and a peer beyond that has its connection
// attempt dropped and repeats it a second later.
const BACKLOG: i32 = 1024;

fn bind_loopback(port: u16) -> mlua::Result<TcpListener> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .map_err(|error| HttpError::lua("listen", error))?;
    // Listening again only changes the backlog. Where the system does not
    // allow that, the listener keeps the one it has.
    let _ = socket2::SockRef::from(&listener).listen(BACKLOG);
    listener
        .set_nonblocking(true)
        .map_err(|error| HttpError::lua("listen", error))?;
    Ok(listener)
}

pub(crate) fn module(
    lua: &Lua,
    trust: Option<Arc<rustls::ClientConfig>>,
    limits: crate::HttpLimits,
) -> mlua::Result<Table> {
    provider(lua, trust, Resolver::default(), limits)
}

#[cfg(test)]
pub(crate) fn module_with_resolver(
    lua: &Lua,
    trust: Option<Arc<rustls::ClientConfig>>,
    resolver: Resolver,
) -> mlua::Result<Table> {
    provider(lua, trust, resolver, crate::HttpLimits::default())
}

fn provider(
    lua: &Lua,
    trust: Option<Arc<rustls::ClientConfig>>,
    resolver: Resolver,
    limits: crate::HttpLimits,
) -> mlua::Result<Table> {
    let provider = lua.create_table()?;
    let slots = Arc::new(Semaphore::new(WORKER_LIMIT));
    let requests = slots.clone();
    let http_trust = trust.clone();
    let http_resolver = resolver.clone();
    provider.raw_set(
        "request",
        lua.create_function(move |lua, args| {
            client::start(
                lua,
                &requests,
                http_trust.clone(),
                http_resolver.clone(),
                args,
            )
        })?,
    )?;
    let listeners = slots.clone();
    provider.raw_set(
        "listen",
        lua.create_function(move |lua, args| server::listen(lua, &listeners, limits, args))?,
    )?;
    let sockets = slots.clone();
    provider.raw_set(
        "websocket",
        lua.create_function(move |lua, args| {
            websocket::connect(lua, &sockets, trust.clone(), resolver.clone(), args)
        })?,
    )?;
    provider.raw_set(
        "listen_websocket",
        lua.create_function(move |lua, args| websocket::listen(lua, &slots, args))?,
    )?;
    Ok(provider)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_a_worker_releases_its_capacity() -> mlua::Result<()> {
        let slots = Arc::new(Semaphore::new(1));
        let first = WorkerSlot::new("fino-http", |error| HttpError::lua("runtime", error));
        let next = WorkerSlot::new("fino-http", |error| HttpError::lua("runtime", error));
        first.start(worker_permit(&slots)?, std::future::pending())?;
        let error = worker_permit(&slots).unwrap_err();
        assert_eq!(error.downcast_ref::<HttpError>().unwrap().kind, "busy");
        first.close()?;
        next.start(worker_permit(&slots)?, std::future::pending())?;
        next.close()?;
        Ok(())
    }
}
