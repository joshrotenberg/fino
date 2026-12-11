use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
};

use http_body_util::{BodyExt, Full};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode, Uri,
    body::{Bytes, Incoming},
    client::conn::http1,
    header::{self, HeaderValue},
};
use hyper_util::rt::TokioIo;
use mlua::{AnyUserData, Error, Lua, Table, Value};
use rustls::{
    ClientConfig,
    pki_types::{DnsName, ServerName},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    sync::{Semaphore, mpsc, oneshot},
    task::JoinHandle,
};
use tokio_rustls::TlsConnector;

use super::{
    BODY_QUEUE, CHUNK, HttpError, REQUEST_LIMIT, WorkerSlot, bytes, header_table, headers,
    resolve::Resolver, tls, worker_permit,
};
use crate::{InterruptHandle, task_resources::ResourceOwner};

mod redirect;

type Head = (StatusCode, HeaderMap);
type Part = Result<Bytes, HttpError>;
type Driver = JoinHandle<Result<(), hyper::Error>>;

const MAX_REDIRECTS: i64 = 10;

enum Target {
    Address(SocketAddr),
    Name(String, u16),
}

struct Outgoing {
    target: Target,
    tls_name: Option<ServerName<'static>>,
    trust: Option<Arc<ClientConfig>>,
    uri: Uri,
    method: Method,
    fields: HeaderMap,
    body: Bytes,
    max_redirects: u8,
}

impl Outgoing {
    fn parse(url: Value, options: Value, trust: Option<Arc<ClientConfig>>) -> mlua::Result<Self> {
        let text = bytes(url, "URL")?;
        let text = text
            .to_str()
            .map_err(|error| HttpError::lua("invalid", error))?;
        let uri: Uri = text
            .parse()
            .map_err(|error| HttpError::lua("invalid", error))?;
        let authority = uri
            .authority()
            .ok_or_else(|| HttpError::lua("invalid", "URL needs a host"))?;
        if !matches!(uri.scheme_str(), Some("http" | "https"))
            || text.contains('#')
            || authority.as_str().contains('@')
        {
            return Err(HttpError::lua(
                "invalid",
                "expected an absolute HTTP or HTTPS URL without credentials or a fragment",
            ));
        }
        let secure = uri.scheme_str() == Some("https");
        let port = uri.port_u16().unwrap_or(default_port(secure));
        if port == 0
            || (authority.as_str().contains(':')
                && !authority.as_str().ends_with(']')
                && uri.port_u16().is_none())
        {
            return Err(HttpError::lua(
                "invalid",
                "URL port must be between 1 and 65535",
            ));
        }
        let host = authority.host();
        let (target, server_name) = if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>()
        {
            (
                Target::Address(SocketAddr::new(ip, port)),
                ServerName::IpAddress(ip.into()),
            )
        } else {
            let localhost = host.eq_ignore_ascii_case("localhost");
            let name = DnsName::try_from(if localhost { "localhost" } else { host })
                .map_err(|error| HttpError::lua("invalid", error))?;
            let target = if localhost {
                Target::Address(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
            } else {
                Target::Name(host.to_owned(), port)
            };
            (target, ServerName::DnsName(name.to_owned()))
        };
        let mut method = Method::GET;
        let mut fields = HeaderMap::new();
        let mut body = Bytes::new();
        let mut max_redirects = 0;
        match options {
            Value::Nil => {}
            Value::Table(options) => {
                for pair in options.pairs::<Value, Value>() {
                    let (key, value) = pair?;
                    let key = bytes(key, "option name")?;
                    match key.as_bytes().as_ref() {
                        b"method" => {
                            method = Method::from_bytes(&bytes(value, "method")?.as_bytes())
                                .map_err(|error| HttpError::lua("invalid", error))?;
                        }
                        b"headers" => fields = headers(value)?,
                        b"body" => {
                            let data = bytes(value, "request body")?;
                            if data.as_bytes().len() > REQUEST_LIMIT {
                                return Err(HttpError::lua(
                                    "invalid",
                                    "request body exceeds 1 MiB",
                                ));
                            }
                            body = Bytes::copy_from_slice(&data.as_bytes());
                        }
                        b"max_redirects" => match value {
                            Value::Integer(limit) if (0..=MAX_REDIRECTS).contains(&limit) => {
                                max_redirects = limit as u8;
                            }
                            _ => {
                                return Err(HttpError::lua(
                                    "invalid",
                                    "max_redirects must be an integer between 0 and 10",
                                ));
                            }
                        },
                        _ => return Err(HttpError::lua("invalid", "unknown request option")),
                    }
                }
            }
            _ => return Err(HttpError::lua("invalid", "request options must be a table")),
        }
        if method == Method::CONNECT {
            return Err(HttpError::lua(
                "invalid",
                "CONNECT tunnels are outside the HTTP request API",
            ));
        }
        if max_redirects != 0 {
            fluent_uri::Uri::parse(text.as_ref())
                .map_err(|error| HttpError::lua("invalid", error))?;
        }
        fields
            .try_insert(
                header::HOST,
                HeaderValue::from_str(authority.as_str())
                    .map_err(|error| HttpError::lua("invalid", error))?,
            )
            .map_err(|error| HttpError::lua("invalid", error))?;
        fields
            .try_insert(header::CONNECTION, HeaderValue::from_static("close"))
            .map_err(|error| HttpError::lua("invalid", error))?;
        Ok(Self {
            target,
            tls_name: secure.then_some(server_name),
            trust,
            uri,
            method,
            fields,
            body,
            max_redirects,
        })
    }

    fn request(&self) -> Result<Request<Full<Bytes>>, HttpError> {
        let mut target = self.uri.path().to_owned();
        if target.is_empty() {
            target.push('/');
        }
        if let Some(query) = self.uri.query() {
            target.push('?');
            target.push_str(query);
        }
        let mut request = Request::builder()
            .method(self.method.clone())
            .uri(target)
            .body(Full::new(self.body.clone()))
            .map_err(|error| HttpError::new("invalid", error))?;
        *request.headers_mut() = self.fields.clone();
        Ok(request)
    }

    async fn connect(&mut self, resolver: &Resolver) -> Result<TcpStream, HttpError> {
        let connect_error = |error| HttpError::new("connect", error);
        match &self.target {
            Target::Address(address) => TcpStream::connect(*address).await.map_err(connect_error),
            Target::Name(host, port) => {
                let addresses = resolver.lookup(host.clone(), *port).await?;
                let socket = TcpStream::connect(addresses.as_slice())
                    .await
                    .map_err(connect_error)?;
                self.target = Target::Address(socket.peer_addr().map_err(connect_error)?);
                Ok(socket)
            }
        }
    }

    async fn send(
        &mut self,
        resolver: &Resolver,
    ) -> Result<(Response<Incoming>, Driver), HttpError> {
        let request = self.request()?;
        let socket = self.connect(resolver).await?;
        if let Some(name) = &self.tls_name {
            let config = tls::trust(self.trust.as_ref())?;
            let stream = TlsConnector::from(config)
                .connect(name.clone(), socket)
                .await
                .map_err(|error| HttpError::new("tls", error))?;
            send_http(stream, request).await
        } else {
            send_http(socket, request).await
        }
    }

    async fn response(mut self, resolver: &Resolver) -> Result<Response<Incoming>, HttpError> {
        let mut remaining = self.max_redirects;
        loop {
            let (response, driver) = self.send(resolver).await?;
            if self.max_redirects == 0 {
                return Ok(response);
            }
            let status = response.status();
            let Some(target) = redirect::target(&self.uri, status, response.headers(), remaining)?
            else {
                return Ok(response);
            };
            // A redirect body can be arbitrarily large or never finish.
            drop(response);
            driver.abort();
            let _ = driver.await;

            // Same-origin validation keeps the connected address and verified TLS name.
            self.uri = target;
            redirect::rewrite_request(status, &mut self.method, &mut self.fields, &mut self.body);
            remaining -= 1;
        }
    }
}

fn default_port(secure: bool) -> u16 {
    if secure { 443 } else { 80 }
}

async fn send_http<I>(
    transport: I,
    request: Request<Full<Bytes>>,
) -> Result<(Response<Incoming>, Driver), HttpError>
where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, connection) = http1::handshake(TokioIo::new(transport))
        .await
        .map_err(|error| HttpError::new("protocol", error))?;
    let driver = tokio::spawn(connection);
    let response = sender
        .send_request(request)
        .await
        .map_err(|error| HttpError::new("protocol", error))?;
    Ok((response, driver))
}

async fn stream(
    outgoing: Outgoing,
    resolver: Resolver,
    ready: oneshot::Sender<Result<Head, HttpError>>,
    chunks: mpsc::Sender<Part>,
) {
    let (parts, mut body) = match outgoing.response(&resolver).await {
        Ok(response) => response.into_parts(),
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    if ready.send(Ok((parts.status, parts.headers))).is_err() {
        return;
    }
    while let Some(frame) = body.frame().await {
        let mut data = match frame {
            Ok(frame) => match frame.into_data() {
                Ok(data) => data,
                Err(_) => continue,
            },
            Err(error) => {
                let _ = chunks.send(Err(HttpError::new("body", error))).await;
                return;
            }
        };
        while !data.is_empty() {
            let part = data.split_to(data.len().min(CHUNK));
            if chunks.send(Ok(part)).await.is_err() {
                return;
            }
        }
    }
}

struct BodyReader {
    chunks: mpsc::Receiver<Part>,
    pending: Bytes,
    failure: Option<HttpError>,
}

impl BodyReader {
    fn read(&mut self, size: usize) -> mlua::Result<Option<Bytes>> {
        if let Some(error) = &self.failure {
            return Err(Error::external(error.clone()));
        }
        if self.pending.is_empty() {
            match self.chunks.try_recv() {
                Ok(Ok(bytes)) => self.pending = bytes,
                Ok(Err(error)) => {
                    self.failure = Some(error.clone());
                    return Err(Error::external(error));
                }
                Err(mpsc::error::TryRecvError::Empty) => return Ok(None),
                Err(mpsc::error::TryRecvError::Disconnected) => return Ok(Some(Bytes::new())),
            }
        }
        Ok(Some(self.pending.split_to(size.min(self.pending.len()))))
    }
}

pub(super) fn start(
    lua: &Lua,
    slots: &Arc<Semaphore>,
    trust: Option<Arc<ClientConfig>>,
    resolver: Resolver,
    (owner, url, options): (AnyUserData, Value, Value),
) -> mlua::Result<Table> {
    let outgoing = Outgoing::parse(url, options, trust)?;
    let owner = owner.borrow::<ResourceOwner>()?.clone();
    let permit = worker_permit(slots)?;
    let worker = WorkerSlot::owned(&owner)?;
    let (ready, head) = oneshot::channel::<Result<Head, HttpError>>();
    let (chunks, incoming) = mpsc::channel(BODY_QUEUE);
    let head = Arc::new(Mutex::new(Some(head)));
    let reader = Arc::new(Mutex::new(Some(BodyReader {
        chunks: incoming,
        pending: Bytes::new(),
        failure: None,
    })));
    let drop_head = head.clone();
    let drop_reader = reader.clone();
    owner.register(move || {
        drop_head.lock().unwrap().take();
        drop_reader.lock().unwrap().take();
        Ok(())
    })?;

    let connection = lua.create_table()?;
    let poll_head = head.clone();
    let failed_head = worker.clone();
    connection.raw_set(
        "poll_head",
        lua.create_function(move |lua, ()| {
            let mut slot = poll_head.lock().unwrap();
            let head = slot
                .as_mut()
                .ok_or_else(|| HttpError::lua("closed", "response head was already consumed"))?;
            let (status, headers) = match head.try_recv() {
                Ok(response) => {
                    slot.take();
                    match response {
                        Ok(response) => response,
                        Err(error) => {
                            failed_head.close()?;
                            return Err(Error::external(error));
                        }
                    }
                }
                Err(oneshot::error::TryRecvError::Empty) => return Ok(None),
                Err(oneshot::error::TryRecvError::Closed) => {
                    failed_head.close()?;
                    return Err(HttpError::lua("closed", "response did not arrive"));
                }
            };
            let table = lua.create_table()?;
            table.raw_set("status", status.as_u16())?;
            table.raw_set("headers", header_table(lua, &headers)?)?;
            Ok(Some(table))
        })?,
    )?;

    let read = reader.clone();
    let failed_read = worker.clone();
    connection.raw_set(
        "try_read",
        lua.create_function(move |lua, size: Value| {
            let size = match size {
                Value::Nil => CHUNK,
                Value::Integer(size) if (1..=CHUNK as i64).contains(&size) => size as usize,
                _ => {
                    return Err(HttpError::lua(
                        "invalid",
                        "read size must be an integer between 1 and 16384",
                    ));
                }
            };
            let mut slot = read.lock().unwrap();
            let bytes = match slot.as_mut().map(|reader| reader.read(size)) {
                Some(Ok(bytes)) => bytes,
                Some(Err(error)) => {
                    failed_read.close()?;
                    return Err(error);
                }
                None => Some(Bytes::new()),
            };
            bytes.map(|data| lua.create_string(data)).transpose()
        })?,
    )?;
    let close = worker.clone();
    connection.raw_set(
        "close",
        lua.create_function(move |_, ()| {
            head.lock().unwrap().take();
            reader.lock().unwrap().take();
            close.close()
        })?,
    )?;
    connection.set_readonly(true);
    InterruptHandle::check_active()?;
    worker.start(permit, stream(outgoing, resolver, ready, chunks))?;
    Ok(connection)
}
