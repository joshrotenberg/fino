use std::{
    net::TcpListener as StdListener,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use hyper::{StatusCode, Uri, header};
use mlua::{AnyUserData, Error, Lua, Table, Value};
use rustls::ClientConfig;
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
    sync::{Semaphore, mpsc, oneshot},
    task::JoinSet,
};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async_with_config, client_async_with_config,
    tungstenite::{
        Error as WsError, Message,
        handshake::server::{ErrorResponse, Request},
        protocol::{CloseFrame, WebSocketConfig, frame::coding::CloseCode},
    },
};

use super::{
    HttpError, Resolver, WorkerSlot, bind_loopback, bytes, endpoint::Endpoint, listen_port, tls,
    worker, worker_permit,
};
use crate::{InterruptHandle, event_loop::Signal, task_resources::ResourceOwner};

const CONNECTIONS: usize = 8;
const QUEUE: usize = 4;
const MESSAGE_LIMIT: usize = 1024 * 1024;
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

type Failure = Arc<Mutex<Option<HttpError>>>;
type PeerResult = Result<Peer, HttpError>;
type Delivery = oneshot::Sender<Result<(), HttpError>>;

struct SendRequest {
    message: Message,
    done: Delivery,
}

enum Finish {
    Closed,
    PeerClose,
    LocalClose(Delivery),
}

struct Peer {
    commands: mpsc::Sender<SendRequest>,
    messages: mpsc::Receiver<Message>,
    failure: Failure,
    progress: Signal,
}

struct Session {
    commands: mpsc::Receiver<SendRequest>,
    messages: mpsc::Sender<Message>,
    failure: Failure,
    /// Fires whenever a task waiting on this socket should look again: a
    /// message arrived, a send was taken or settled, or the session ended.
    progress: Signal,
}

fn socket_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(MESSAGE_LIMIT))
        .max_frame_size(Some(MESSAGE_LIMIT))
        .max_write_buffer_size(MESSAGE_LIMIT + 256 * 1024)
}

impl Session {
    fn pair() -> (Self, Peer) {
        let (send, commands) = mpsc::channel(QUEUE);
        let (messages, receive) = mpsc::channel(QUEUE);
        let failure = Arc::new(Mutex::new(Some(HttpError::new(
            "closed",
            "WebSocket transport was closed",
        ))));
        let progress = Signal::default();
        (
            Self {
                commands,
                messages,
                failure: failure.clone(),
                progress: progress.clone(),
            },
            Peer {
                commands: send,
                messages: receive,
                failure,
                progress,
            },
        )
    }

    async fn run<S: AsyncRead + AsyncWrite + Unpin>(self, socket: WebSocketStream<S>) {
        let progress = self.progress.clone();
        progress.notify_after(self.exchange(socket)).await;
    }

    async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(mut self, socket: WebSocketStream<S>) {
        let (mut writer, mut reader) = socket.split();
        let progress = self.progress.clone();
        let received = async {
            while let Some(message) = reader.next().await {
                match message? {
                    message @ (Message::Text(_) | Message::Binary(_)) => {
                        if self.messages.send(message).await.is_err() {
                            break;
                        }
                        progress.notify_all();
                    }
                    Message::Close(_) => return Ok(Finish::PeerClose),
                    _ => {}
                }
            }
            Ok(Finish::Closed)
        };
        let sent = async {
            while let Some(request) = self.commands.recv().await {
                progress.notify_all();
                let closing = request.message.is_close();
                let result = writer
                    .send(request.message)
                    .await
                    .map_err(|error| HttpError::new("websocket", error));
                if closing && result.is_ok() {
                    return Ok(Finish::LocalClose(request.done));
                }
                let failed = result.as_ref().err().cloned();
                let _ = request.done.send(result);
                progress.notify_all();
                if let Some(error) = failed {
                    return Err(error);
                }
            }
            Ok(Finish::Closed)
        };
        let result = tokio::select! {
            result = received => result.map_err(|error: WsError| HttpError::new("websocket", error)),
            result = sent => result,
        };
        let result = match result {
            Ok(finish @ (Finish::PeerClose | Finish::LocalClose(_))) => {
                let local_close = matches!(finish, Finish::LocalClose(_));
                let drained = tokio::time::timeout(CLOSE_TIMEOUT, async move {
                    if local_close {
                        while let Some(Ok(message)) = reader.next().await {
                            if message.is_close() {
                                break;
                            }
                        }
                    }
                    // Reading a peer Close can queue a reply. Flush before shutting down the transport.
                    writer
                        .flush()
                        .await
                        .map_err(|error| HttpError::new("websocket", error))?;
                    let socket = writer
                        .reunite(reader)
                        .unwrap_or_else(|_| unreachable!("split halves belong to one socket"));
                    let _ = socket.into_inner().shutdown().await;
                    Ok(())
                })
                .await;
                if let Finish::LocalClose(done) = finish {
                    let _ = done.send(Ok(()));
                    progress.notify_all();
                    Ok(())
                } else {
                    drained.unwrap_or_else(|_| {
                        Err(HttpError::new(
                            "websocket",
                            "WebSocket closing handshake timed out",
                        ))
                    })
                }
            }
            Ok(Finish::Closed) => Ok(()),
            Err(error) => Err(error),
        };
        *self.failure.lock().unwrap() = result.err();
    }
}

impl Peer {
    fn table(self, lua: &Lua, worker: Option<WorkerSlot>) -> mlua::Result<Table> {
        let table = lua.create_table()?;
        table.raw_set("ready", self.progress.clone())?;
        let mut messages = self.messages;
        let failure = self.failure.clone();
        let finished = worker.clone();
        table.raw_set(
            "poll_receive",
            lua.create_function_mut(move |lua, ()| match messages.try_recv() {
                Ok(message) => {
                    let binary = message.is_binary();
                    let data = message.into_data();
                    let item = lua.create_table()?;
                    item.raw_set("type", if binary { "binary" } else { "text" })?;
                    item.raw_set("data", lua.create_string(&data)?)?;
                    item.set_readonly(true);
                    Ok((Some(item), false))
                }
                Err(mpsc::error::TryRecvError::Empty) => Ok((None, false)),
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    if let Some(worker) = &finished {
                        worker.close()?;
                    }
                    if let Some(error) = failure.lock().unwrap().clone() {
                        return Err(Error::external(error));
                    }
                    Ok((None, true))
                }
            })?,
        )?;
        let commands = self.commands;
        let failure = self.failure;
        table.raw_set(
            "try_send",
            lua.create_function(move |lua, (data, binary): (Value, bool)| {
                let pending = match commands.try_reserve() {
                    Ok(pending) => pending,
                    Err(mpsc::error::TrySendError::Full(_)) => return Ok(None),
                    Err(mpsc::error::TrySendError::Closed(_)) if data.is_nil() => {
                        if let Some(worker) = &worker {
                            worker.close()?;
                        }
                        return lua.create_function(|_, ()| Ok(true)).map(Some);
                    }
                    Err(mpsc::error::TrySendError::Closed(_)) => return Err(closed(&failure)),
                };
                let message = if data.is_nil() {
                    Message::Close(Some(CloseFrame {
                        code: CloseCode::Normal,
                        reason: "".into(),
                    }))
                } else {
                    let data = bytes(data, "WebSocket message")?;
                    let data = data.as_bytes();
                    if data.len() > MESSAGE_LIMIT {
                        return Err(HttpError::lua("invalid", "WebSocket message exceeds 1 MiB"));
                    }
                    if binary {
                        Message::binary(data.to_vec())
                    } else {
                        let text = std::str::from_utf8(&data)
                            .map_err(|error| HttpError::lua("invalid", error))?;
                        Message::text(text.to_owned())
                    }
                };
                let closing = message.is_close();
                let (done, mut result) = oneshot::channel::<Result<(), HttpError>>();
                let failure = failure.clone();
                let finished = if closing { worker.clone() } else { None };
                let poll = lua.create_function_mut(move |_, ()| {
                    let settled = match result.try_recv() {
                        Ok(result) => result.map_err(Error::external),
                        Err(oneshot::error::TryRecvError::Empty) => return Ok(false),
                        Err(oneshot::error::TryRecvError::Closed) if closing => Ok(()),
                        Err(oneshot::error::TryRecvError::Closed) => Err(closed(&failure)),
                    };
                    if let Some(worker) = &finished {
                        worker.close()?;
                    }
                    settled.map(|()| true)
                })?;
                pending.send(SendRequest { message, done });
                Ok(Some(poll))
            })?,
        )?;
        table.set_readonly(true);
        Ok(table)
    }
}

fn closed(failure: &Failure) -> Error {
    failure
        .lock()
        .unwrap()
        .clone()
        .map(Error::external)
        .unwrap_or_else(|| HttpError::lua("closed", "WebSocket is closed"))
}

fn destination(text: &str) -> mlua::Result<(Uri, Endpoint)> {
    let invalid = || {
        HttpError::lua(
            "invalid",
            "expected an absolute ws:// or wss:// URL without credentials or fragment",
        )
    };
    let uri: Uri = text.parse().map_err(|_| invalid())?;
    let authority = uri.authority().ok_or_else(invalid)?;
    if !matches!(uri.scheme_str(), Some("ws" | "wss"))
        || text.contains('#')
        || authority.as_str().contains('@')
    {
        return Err(invalid());
    }
    let port = if uri.scheme_str() == Some("wss") {
        443
    } else {
        80
    };
    let endpoint = Endpoint::parse(authority, port)?;
    let uri = if let Some(target) = uri
        .path_and_query()
        .filter(|target| target.as_str().starts_with('?'))
    {
        let target = format!("/{}", target.as_str())
            .parse()
            .map_err(|error| HttpError::lua("invalid", error))?;
        let mut parts = uri.into_parts();
        parts.path_and_query = Some(target);
        Uri::from_parts(parts).map_err(|error| HttpError::lua("invalid", error))?
    } else {
        uri
    };
    Ok((uri, endpoint))
}

async fn dial(
    uri: Uri,
    mut endpoint: Endpoint,
    trust: Option<Arc<ClientConfig>>,
    resolver: Resolver,
    ready: oneshot::Sender<PeerResult>,
    opened: Signal,
) {
    let socket = match endpoint.connect(&resolver).await {
        Ok(socket) => socket,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    if uri.scheme_str() == Some("wss") {
        match tls::connect(socket, endpoint.server_name(), trust.as_ref()).await {
            Ok(tls) => upgrade(uri, tls, ready, opened).await,
            Err(error) => {
                let _ = ready.send(Err(error));
            }
        }
    } else {
        upgrade(uri, socket, ready, opened).await;
    }
}

async fn upgrade<S: AsyncRead + AsyncWrite + Unpin>(
    uri: Uri,
    stream: S,
    ready: oneshot::Sender<PeerResult>,
    opened: Signal,
) {
    let socket = match client_async_with_config(uri, stream, Some(socket_config())).await {
        Ok((socket, _)) => socket,
        Err(error) => {
            let _ = ready.send(Err(HttpError::new("websocket_handshake", error)));
            return;
        }
    };
    let (session, peer) = Session::pair();
    if ready.send(Ok(peer)).is_ok() {
        opened.notify_all();
        session.run(socket).await;
    }
}

pub(super) fn connect(
    lua: &Lua,
    slots: &Arc<Semaphore>,
    trust: Option<Arc<ClientConfig>>,
    resolver: Resolver,
    (owner, url): (AnyUserData, Value),
) -> mlua::Result<Table> {
    let url = bytes(url, "WebSocket URL")?;
    let url = url
        .to_str()
        .map_err(|error| HttpError::lua("invalid", error))?;
    let (uri, endpoint) = destination(url.as_ref())?;
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let permit = worker_permit(slots)?;
    let worker = worker(&owner)?;
    let (ready, mut connected) = oneshot::channel::<PeerResult>();
    let result = lua.create_table()?;
    let handshake_worker = worker.clone();
    result.raw_set(
        "poll_open",
        lua.create_function_mut(move |lua, ()| match connected.try_recv() {
            Ok(Ok(peer)) => peer.table(lua, Some(handshake_worker.clone())).map(Some),
            Ok(Err(error)) => {
                handshake_worker.close()?;
                Err(Error::external(error))
            }
            Err(oneshot::error::TryRecvError::Empty) => Ok(None),
            Err(oneshot::error::TryRecvError::Closed) => Err(HttpError::lua(
                "closed",
                "WebSocket handshake did not finish",
            )),
        })?,
    )?;
    // For a caller that stops waiting. The socket that `poll_open` returned
    // has the worker then, and is closed through `try_send`.
    let abandoned = worker.clone();
    result.raw_set(
        "close",
        lua.create_function(move |_, ()| abandoned.close())?,
    )?;
    let opened = Signal::default();
    result.raw_set("ready", opened.clone())?;
    result.set_readonly(true);
    InterruptHandle::check_active()?;
    let task = dial(uri, endpoint, trust, resolver, ready, opened.clone());
    worker.start(permit, opened.notify_after(task))?;
    Ok(result)
}

async fn serve(listener: StdListener, incoming: mpsc::Sender<PeerResult>, queued: Signal) {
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
                let incoming = incoming.clone();
                let queued = queued.clone();
                active.spawn(async move {
                    let handshake = accept_hdr_async_with_config(socket, |request: &Request, response| {
                        if request.headers().contains_key(header::ORIGIN) {
                            let mut forbidden = ErrorResponse::new(None);
                            *forbidden.status_mut() = StatusCode::FORBIDDEN;
                            Err(forbidden)
                        } else {
                            Ok(response)
                        }
                    }, Some(socket_config()));
                    if let Ok(Ok(socket)) = tokio::time::timeout(Duration::from_secs(10), handshake).await {
                        let (session, peer) = Session::pair();
                        if incoming.send(Ok(peer)).await.is_ok() {
                            queued.notify_all();
                            session.run(socket).await;
                        }
                    }
                });
            }
            _ = active.join_next(), if !active.is_empty() => {}
        }
    }
}

pub(super) fn listen(
    lua: &Lua,
    slots: &Arc<Semaphore>,
    (owner, port): (AnyUserData, Value),
) -> mlua::Result<Table> {
    let port = listen_port(port)?;
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let permit = worker_permit(slots)?;
    let worker = worker(&owner)?;
    let (incoming, queue) = mpsc::channel::<PeerResult>(CONNECTIONS);
    let queue = Arc::new(Mutex::new(Some(queue)));
    let cleanup = queue.clone();
    owner.register(move || {
        cleanup.lock().unwrap().take();
        Ok(())
    })?;
    InterruptHandle::check_active()?;
    let listener = bind_loopback(port)?;
    let addr = listener
        .local_addr()
        .map_err(|error| HttpError::lua("listen", error))?;
    let result = lua.create_table()?;
    result.raw_set("url", format!("ws://{addr}"))?;
    let accepted = queue.clone();
    result.raw_set(
        "poll_accept",
        lua.create_function(move |lua, ()| {
            let mut queue = accepted.lock().unwrap();
            let queue = queue
                .as_mut()
                .ok_or_else(|| HttpError::lua("closed", "WebSocket listener is closed"))?;
            match queue.try_recv() {
                Ok(result) => result.map_err(Error::external)?.table(lua, None).map(Some),
                Err(mpsc::error::TryRecvError::Empty) => Ok(None),
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    Err(HttpError::lua("closed", "WebSocket listener stopped"))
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
    let ready = Signal::default();
    result.raw_set("ready", ready.clone())?;
    result.set_readonly(true);
    let task = serve(listener, incoming, ready.clone());
    worker.start(permit, ready.notify_after(task))?;
    Ok(result)
}
