use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener as StdListener},
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use hyper::{StatusCode, Uri, header};
use mlua::{AnyUserData, Error, Lua, Table, Value};
use tokio::{
    net::{TcpListener, TcpStream},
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

use super::{HttpError, WorkerSlot, bind_loopback, bytes, listen_port, worker_permit};
use crate::{InterruptHandle, task_resources::ResourceOwner};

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
}

struct Session {
    commands: mpsc::Receiver<SendRequest>,
    messages: mpsc::Sender<Message>,
    failure: Failure,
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
        (
            Self {
                commands,
                messages,
                failure: failure.clone(),
            },
            Peer {
                commands: send,
                messages: receive,
                failure,
            },
        )
    }

    async fn run(mut self, socket: WebSocketStream<TcpStream>) {
        let (mut writer, mut reader) = socket.split();
        let received = async {
            while let Some(message) = reader.next().await {
                match message? {
                    message @ (Message::Text(_) | Message::Binary(_)) => {
                        if self.messages.send(message).await.is_err() {
                            break;
                        }
                    }
                    Message::Close(_) => return Ok(Finish::PeerClose),
                    _ => {}
                }
            }
            Ok(Finish::Closed)
        };
        let sent = async {
            while let Some(request) = self.commands.recv().await {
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
            // Tungstenite queues the close reply when it reads the peer's frame.
            Ok(Finish::PeerClose) => writer
                .flush()
                .await
                .map_err(|error| HttpError::new("websocket", error)),
            Ok(Finish::LocalClose(done)) => {
                let _ = tokio::time::timeout(CLOSE_TIMEOUT, async {
                    while let Some(Ok(message)) = reader.next().await {
                        if message.is_close() {
                            let _ = writer.flush().await;
                            break;
                        }
                    }
                })
                .await;
                drop(reader);
                drop(writer);
                let _ = done.send(Ok(()));
                Ok(())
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

fn address(text: &str) -> mlua::Result<SocketAddr> {
    let invalid = || {
        HttpError::lua(
            "invalid",
            "expected a ws:// URL with a loopback address and without credentials or fragment",
        )
    };
    let uri: Uri = text.parse().map_err(|_| invalid())?;
    let authority = uri.authority().ok_or_else(invalid)?;
    if uri.scheme_str() != Some("ws") || text.contains('#') || authority.as_str().contains('@') {
        return Err(invalid());
    }
    let host = authority.host();
    let ip = if host.eq_ignore_ascii_case("localhost") {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        host.trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .map_err(|_| invalid())?
    };
    if !ip.is_loopback() {
        return Err(invalid());
    }
    let port = uri.port_u16().unwrap_or(80);
    if port == 0 || (authority.as_str().len() > host.len() && uri.port_u16().is_none()) {
        return Err(HttpError::lua(
            "invalid",
            "URL port must be between 1 and 65535",
        ));
    }
    Ok(SocketAddr::new(ip, port))
}

async fn dial(text: String, address: SocketAddr, ready: oneshot::Sender<PeerResult>) {
    let connected = async {
        let stream = TcpStream::connect(address)
            .await
            .map_err(|error| HttpError::new("connect", error))?;
        client_async_with_config(text, stream, Some(socket_config()))
            .await
            .map(|(socket, _)| socket)
            .map_err(|error| HttpError::new("websocket_handshake", error))
    }
    .await;
    let socket = match connected {
        Ok(socket) => socket,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let (session, peer) = Session::pair();
    if ready.send(Ok(peer)).is_ok() {
        session.run(socket).await;
    }
}

pub(super) fn connect(
    lua: &Lua,
    slots: &Arc<Semaphore>,
    (owner, url): (AnyUserData, Value),
) -> mlua::Result<Table> {
    let url = bytes(url, "WebSocket URL")?;
    let url = url
        .to_str()
        .map_err(|error| HttpError::lua("invalid", error))?;
    let remote = address(url.as_ref())?;
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let permit = worker_permit(slots)?;
    let worker = WorkerSlot::owned(&owner)?;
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
    result.set_readonly(true);
    InterruptHandle::check_active()?;
    worker.start(permit, dial(url.to_string(), remote, ready))?;
    Ok(result)
}

async fn serve(listener: StdListener, incoming: mpsc::Sender<PeerResult>) {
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
    let worker = WorkerSlot::owned(&owner)?;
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
    result.set_readonly(true);
    worker.start(permit, serve(listener, incoming))?;
    Ok(result)
}
