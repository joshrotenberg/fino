use std::{
    convert::Infallible,
    net::{Ipv4Addr, TcpListener as StdListener},
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::Duration,
};

use http_body_util::{BodyExt, LengthLimitError, Limited};
use hyper::{
    HeaderMap, Request, Response, StatusCode,
    body::{Body, Bytes, Frame, Incoming, SizeHint},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use mlua::{AnyUserData, Error, Lua, LuaString, Table, Value};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, mpsc, oneshot},
    task::JoinSet,
};

use super::{
    BODY_QUEUE, CHUNK, HttpError, REQUEST_LIMIT, WorkerSlot, header_table, headers, worker_permit,
};
use crate::{InterruptHandle, task_resources::ResourceOwner};

const CONNECTIONS: usize = 8;

struct OutgoingBody(Option<mpsc::Receiver<Bytes>>);

impl Body for OutgoingBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.0.as_mut() {
            Some(body) => body
                .poll_recv(context)
                .map(|data| data.map(|data| Ok(Frame::data(data)))),
            None => Poll::Ready(None),
        }
    }

    fn size_hint(&self) -> SizeHint {
        if self.0.is_some() {
            SizeHint::default()
        } else {
            SizeHint::with_exact(0)
        }
    }
}

struct Exchange {
    method: String,
    target: String,
    headers: HeaderMap,
    body: Bytes,
    respond: oneshot::Sender<Response<OutgoingBody>>,
}

fn empty(status: StatusCode) -> Response<OutgoingBody> {
    let mut response = Response::new(OutgoingBody(None));
    *response.status_mut() = status;
    response
}

async fn exchange(
    request: Request<Incoming>,
    incoming: mpsc::Sender<Result<Exchange, HttpError>>,
) -> Response<OutgoingBody> {
    let (parts, stream) = request.into_parts();
    let body = match tokio::time::timeout(
        Duration::from_secs(10),
        Limited::new(stream, REQUEST_LIMIT).collect(),
    )
    .await
    {
        Ok(Ok(body)) => body.to_bytes(),
        Ok(Err(error)) if error.is::<LengthLimitError>() => {
            return empty(StatusCode::PAYLOAD_TOO_LARGE);
        }
        Ok(Err(_)) => return empty(StatusCode::BAD_REQUEST),
        Err(_) => return empty(StatusCode::REQUEST_TIMEOUT),
    };
    let (respond, response) = oneshot::channel();
    let pending = Exchange {
        method: parts.method.to_string(),
        target: parts.uri.to_string(),
        headers: parts.headers,
        body,
        respond,
    };
    if incoming.send(Ok(pending)).await.is_err() {
        return empty(StatusCode::SERVICE_UNAVAILABLE);
    }
    response
        .await
        .unwrap_or_else(|_| empty(StatusCode::SERVICE_UNAVAILABLE))
}

async fn serve(listener: StdListener, incoming: mpsc::Sender<Result<Exchange, HttpError>>) {
    let listener = match TcpListener::from_std(listener) {
        Ok(listener) => listener,
        Err(error) => {
            let _ = incoming.send(Err(HttpError::new("listen", error))).await;
            return;
        }
    };
    let mut active = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept(), if active.len() < CONNECTIONS => {
                let socket = match accepted {
                    Ok((socket, _)) => socket,
                    Err(error) if matches!(error.kind(), std::io::ErrorKind::Interrupted | std::io::ErrorKind::ConnectionAborted) => continue,
                    Err(error) => {
                        let _ = incoming.send(Err(HttpError::new("accept", error))).await;
                        return;
                    }
                };
                let queue = incoming.clone();
                active.spawn(async move {
                    let service = service_fn(move |request| {
                        let queue = queue.clone();
                        async move { Ok::<_, Infallible>(exchange(request, queue).await) }
                    });
                    let _ = http1::Builder::new()
                        .keep_alive(false)
                        .timer(TokioTimer::new())
                        .header_read_timeout(Duration::from_secs(10))
                        .serve_connection(TokioIo::new(socket), service)
                        .await;
                });
            }
            _ = active.join_next(), if !active.is_empty() => {}
        }
    }
}

fn writer(lua: &Lua, body: mpsc::Sender<Bytes>) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    let sender = Arc::new(Mutex::new(Some(body)));
    let write = sender.clone();
    table.raw_set(
        "try_write",
        lua.create_function(move |_, (data, offset): (LuaString, usize)| {
            let bytes = data.as_bytes();
            let tail = bytes
                .get(offset..)
                .ok_or_else(|| HttpError::lua("invalid", "body write offset is out of range"))?;
            let sender = write.lock().unwrap();
            let Some(sender) = sender.as_ref() else {
                return Ok(None);
            };
            if tail.is_empty() {
                return Ok(Some(0));
            }
            let count = tail.len().min(CHUNK);
            match sender.try_reserve() {
                Ok(permit) => {
                    permit.send(Bytes::copy_from_slice(&tail[..count]));
                    Ok(Some(count))
                }
                Err(mpsc::error::TrySendError::Full(_)) => Ok(Some(0)),
                Err(mpsc::error::TrySendError::Closed(_)) => Ok(None),
            }
        })?,
    )?;
    table.raw_set(
        "close",
        lua.create_function(move |_, ()| {
            sender.lock().unwrap().take();
            Ok(())
        })?,
    )?;
    table.set_readonly(true);
    Ok(table)
}

fn exchange_table(lua: &Lua, exchange: Exchange) -> mlua::Result<Table> {
    let result = lua.create_table()?;
    result.raw_set("method", exchange.method)?;
    result.raw_set("target", exchange.target)?;
    result.raw_set("headers", header_table(lua, &exchange.headers)?)?;
    result.raw_set("body", lua.create_string(exchange.body)?)?;
    let callback = Mutex::new(Some(exchange.respond));
    result.raw_set(
        "respond",
        lua.create_function(move |lua, (status, fields): (Value, Value)| {
            let status = match status {
                Value::Integer(value) if (200..=599).contains(&value) => {
                    StatusCode::from_u16(value as u16)
                        .map_err(|error| HttpError::lua("invalid", error))?
                }
                _ => {
                    return Err(HttpError::lua(
                        "invalid",
                        "response status must be an integer between 200 and 599",
                    ));
                }
            };
            let fields = headers(fields)?;
            let (tx, rx) = mpsc::channel(BODY_QUEUE);
            let writer = writer(lua, tx)?;
            let mut response = Response::new(OutgoingBody(Some(rx)));
            *response.status_mut() = status;
            *response.headers_mut() = fields;
            let send = callback
                .lock()
                .unwrap()
                .take()
                .ok_or_else(|| HttpError::lua("closed", "response was already started"))?;
            send.send(response).map_err(|_| {
                HttpError::lua("closed", "HTTP peer disconnected before the response")
            })?;
            Ok(writer)
        })?,
    )?;
    result.set_readonly(true);
    Ok(result)
}

pub(super) fn listen(
    lua: &Lua,
    slots: &Arc<Semaphore>,
    (owner, port): (AnyUserData, Value),
) -> mlua::Result<Table> {
    let port = match port {
        Value::Nil => 0,
        Value::Integer(port) if (0..=65535).contains(&port) => port as u16,
        _ => {
            return Err(HttpError::lua(
                "invalid",
                "listen port must be an integer between 0 and 65535",
            ));
        }
    };
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let permit = worker_permit(slots)?;
    let worker = WorkerSlot::owned(&owner)?;
    let (incoming, queue) = mpsc::channel::<Result<Exchange, HttpError>>(CONNECTIONS);
    let queue = Arc::new(Mutex::new(Some(queue)));
    let drop_queue = queue.clone();
    owner.register(move || {
        drop_queue.lock().unwrap().take();
        Ok(())
    })?;
    InterruptHandle::check_active()?;
    let listener = StdListener::bind((Ipv4Addr::LOCALHOST, port))
        .map_err(|error| HttpError::lua("listen", error))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| HttpError::lua("listen", error))?;
    let addr = listener
        .local_addr()
        .map_err(|error| HttpError::lua("listen", error))?;
    let result = lua.create_table()?;
    result.raw_set("url", format!("http://{addr}"))?;
    let poll = queue.clone();
    result.raw_set(
        "poll_accept",
        lua.create_function(move |lua, ()| {
            let mut queue = poll.lock().unwrap();
            let queue = queue
                .as_mut()
                .ok_or_else(|| HttpError::lua("closed", "server is closed"))?;
            match queue.try_recv() {
                Ok(result) => exchange_table(lua, result.map_err(Error::external)?).map(Some),
                Err(mpsc::error::TryRecvError::Empty) => Ok(None),
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    Err(HttpError::lua("closed", "server stopped listening"))
                }
            }
        })?,
    )?;
    let close = worker.clone();
    result.raw_set(
        "close",
        lua.create_function(move |_, ()| {
            queue.lock().unwrap().take();
            close.close()
        })?,
    )?;
    result.set_readonly(true);
    worker.start(permit, serve(listener, incoming))?;
    Ok(result)
}
