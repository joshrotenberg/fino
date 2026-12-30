//! Opt-in, callback-scoped MCP sessions.
use std::{
    cell::{Cell, RefCell},
    fmt,
    future::Future,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::{Duration, Instant},
};

use mlua::{Error, Function, IntoLuaMulti, Lua, LuaSerdeExt, MultiValue, Table, Value};
use serde_json::{Map, Value as Json};
use tokio::{process::Command, runtime::Runtime, sync::watch};
use tower_mcp::{
    CallToolResult, ProgressParams, ProgressToken, RequestId,
    client::{
        ClientTransport, HttpClientTransport, McpClient, NotificationHandler, StdioClientTransport,
    },
};

use crate::{
    DeadlineExceeded, InlineLanguage, InterruptHandle, Interrupted, Namespaces, check,
    namespaces::McpEnabled, scoped_call, seconds,
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const CLOSE_TIMEOUT: Duration = Duration::from_millis(500);
const INTERRUPT_POLL: Duration = Duration::from_millis(20);
// HttpClientTransport::with_client retains Tower's default POST budget.
const HTTP_REQUEST_LIMIT: Duration = Duration::from_secs(30);

/// A standard MCP provider failure. Tool-reported errors remain call results.
#[derive(Debug)]
pub struct McpError {
    pub kind: &'static str,
    pub code: Option<i32>,
    message: String,
}

impl McpError {
    fn lua(kind: &'static str, error: impl fmt::Display) -> Error {
        Error::external(Self {
            kind,
            code: None,
            message: error.to_string(),
        })
    }

    fn request(error: tower_mcp::Error) -> Error {
        match error {
            tower_mcp::Error::JsonRpc(rpc) => Error::external(Self {
                kind: "protocol",
                code: Some(rpc.code),
                message: rpc.message,
            }),
            other => Self::lua("transport", other),
        }
    }
}

impl fmt::Display for McpError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "@fino/mcp: {}: {}", self.kind, self.message)
    }
}

impl std::error::Error for McpError {}

fn failure(lua: &Lua, value: Value) -> mlua::Result<Option<Table>> {
    let Value::Error(error) = value else {
        return Ok(None);
    };
    if let Some(failure) = error.downcast_ref::<McpError>() {
        let details = lua.create_table_from([
            ("kind", failure.kind),
            ("message", failure.message.as_str()),
        ])?;
        details.raw_set("code", failure.code)?;
        Ok(Some(details))
    } else if error.downcast_ref::<Interrupted>().is_some() {
        Ok(Some(lua.create_table_from([
            ("kind", "interrupted"),
            ("message", "evaluation interrupted"),
        ])?))
    } else if error.downcast_ref::<DeadlineExceeded>().is_some() {
        Ok(Some(lua.create_table_from([
            ("kind", "deadline"),
            ("message", "evaluation deadline exceeded"),
        ])?))
    } else {
        Ok(None)
    }
}

/// Enable `@fino/mcp` for modules subsequently loaded in this VM and add
/// the provider to `ctx.mcp`. Call before loading the entry point. This is
/// a synchronous provider. In a Tokio host, drive the VM on a dedicated thread
/// outside the async runtime. Use the same interrupt handle to run the script.
pub fn install(lua: &Lua, ctx: &Table, interrupt: InterruptHandle) -> mlua::Result<()> {
    let provider = lua.create_table()?;
    let stdio_interrupt = interrupt.clone();
    provider.raw_set(
        "with_stdio",
        scoped_call::function(
            lua,
            move |lua, (options, callback, settings): (Table, Function, Option<Table>)| {
                stdio_interrupt
                    .run(|| with_stdio(lua, &stdio_interrupt, options, settings.as_ref(), callback))
            },
        )?,
    )?;
    provider.raw_set(
        "with_http",
        scoped_call::function(
            lua,
            move |lua, (url, callback, settings): (String, Function, Option<Table>)| {
                interrupt.run(|| with_http(lua, &interrupt, &url, settings.as_ref(), callback))
            },
        )?,
    )?;
    provider.raw_set("failure", lua.create_function(failure)?)?;
    provider.set_readonly(true);
    ctx.raw_set("mcp", provider)?;
    lua.set_app_data(McpEnabled);
    Ok(())
}

/// Check a file with the MCP extension enabled. This starts no MCP server.
pub fn check_file(path: &Path) -> Result<(), String> {
    check::check_file(path, Namespaces::default().with_mcp())
}

/// Check inline source with the MCP extension enabled.
pub fn check_inline(language: InlineLanguage, source: &str) -> Result<(), String> {
    check::check_inline(language, source, Namespaces::default().with_mcp())
}

fn with_stdio(
    lua: &Lua,
    interrupt: &InterruptHandle,
    options: Table,
    settings: Option<&Table>,
    callback: Function,
) -> mlua::Result<MultiValue> {
    let config = SessionOptions::read(settings)?;
    check_keys(&options, "option", &["args", "command"])?;
    let command = options
        .raw_get::<String>("command")
        .map_err(|e| McpError::lua("invalid", e))?;
    let args = options
        .raw_get::<Vec<String>>("args")
        .map_err(|e| McpError::lua("invalid", e))?;
    let mut command = Command::new(command);
    command.args(args);
    #[cfg(unix)]
    command.process_group(0);
    with_client(lua, interrupt, config, callback, async {
        Ok(StdioClientTransport::spawn_command(&mut command)
            .await?
            .close_timeout(CLOSE_TIMEOUT)
            .process_group_shutdown(cfg!(unix)))
    })
}

fn with_http(
    lua: &Lua,
    interrupt: &InterruptHandle,
    url: &str,
    settings: Option<&Table>,
    callback: Function,
) -> mlua::Result<MultiValue> {
    let url = reqwest::Url::parse(url)
        .map_err(|_| McpError::lua("invalid", "expected an HTTP or HTTPS endpoint URL"))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(McpError::lua(
            "invalid",
            "expected an HTTP or HTTPS endpoint URL without credentials or a fragment",
        ));
    }
    let config = SessionOptions::read(settings)?;
    let timeout = config.timeout;
    if timeout > HTTP_REQUEST_LIMIT {
        return Err(McpError::lua(
            "invalid",
            "HTTP timeout cannot exceed 30 seconds",
        ));
    }
    with_client(lua, interrupt, config, callback, async move {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(timeout)
            .build()
            .map_err(|error| tower_mcp::Error::Transport(error.to_string()))?;
        Ok(HttpClientTransport::with_client(url.to_string(), client))
    })
}

/// Reject a key that would otherwise have no effect.
fn check_keys(table: &Table, what: &str, accepted: &[&str]) -> mlua::Result<()> {
    for pair in table.pairs::<Value, Value>() {
        let (key, _) = pair?;
        let name = match &key {
            Value::String(name) => name.to_string_lossy(),
            other => format!("of type {}", other.type_name()),
        };
        if accepted.contains(&name.as_str()) {
            continue;
        }
        let message = if name == "timeout_ms" && accepted.contains(&"timeout") {
            seconds::REPLACED.to_owned()
        } else {
            format!("unknown {what} {name}, expected {}", accepted.join(" or "))
        };
        return Err(McpError::lua("invalid", message));
    }
    Ok(())
}

struct SessionOptions {
    timeout: Duration,
    on_progress: Option<Function>,
}

impl SessionOptions {
    fn read(settings: Option<&Table>) -> mlua::Result<Self> {
        let Some(settings) = settings else {
            return Ok(Self {
                timeout: REQUEST_TIMEOUT,
                on_progress: None,
            });
        };
        check_keys(settings, "setting", &["on_progress", "timeout"])?;
        let timeout = match settings.raw_get::<Value>("timeout")? {
            Value::Nil => REQUEST_TIMEOUT,
            value => seconds::positive(&value).ok_or_else(|| {
                McpError::lua(
                    "invalid",
                    "timeout must be a finite number of seconds greater than 0",
                )
            })?,
        };
        if Instant::now().checked_add(timeout).is_none() {
            return Err(McpError::lua("invalid", "timeout is too large"));
        }
        Ok(Self {
            timeout,
            on_progress: settings
                .raw_get("on_progress")
                .map_err(|e| McpError::lua("invalid", e))?,
        })
    }
}

fn with_client<T: ClientTransport>(
    lua: &Lua,
    interrupt: &InterruptHandle,
    options: SessionOptions,
    callback: Function,
    connect: impl Future<Output = tower_mcp::Result<T>>,
) -> mlua::Result<MultiValue> {
    if tokio::runtime::Handle::try_current().is_ok() {
        return Err(McpError::lua(
            "runtime",
            "MCP requires running the Fino VM on a thread outside the async runtime",
        ));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| McpError::lua("runtime", e))?;
    interrupt.check()?;
    let (progress, notifications) = match options.on_progress {
        Some(callback) => {
            let (sender, incoming) = watch::channel(None);
            let token = Arc::new(AtomicI64::new(0));
            let active = token.clone();
            let notifications = NotificationHandler::new().on_progress(move |event| {
                let expected = active.load(Ordering::Relaxed);
                if expected != 0 && event.progress_token == ProgressToken::Number(expected) {
                    // Progress is advisory. A busy peer can replace its latest
                    // update without growing a queue or delaying the result.
                    sender.send_replace(Some(event));
                }
            });
            (
                Some(Progress {
                    callback,
                    incoming,
                    token,
                }),
                notifications,
            )
        }
        None => (None, NotificationHandler::new()),
    };
    let client = runtime
        .block_on(async {
            let transport = connect.await?;
            McpClient::connect_with_handler(
                BoundedTransport {
                    transport,
                    interrupt: interrupt.clone(),
                    timeout: options.timeout,
                },
                notifications,
            )
            .await
        })
        .map_err(|error| McpError::lua("connect", error))?;
    let requests = Requests {
        lua,
        runtime: &runtime,
        interrupt,
        timeout: options.timeout,
        next_progress_token: Cell::new(i64::from(progress.is_some())),
        progress: RefCell::new(progress),
    };

    let result = (|| {
        requests.run(client.initialize("fino", env!("CARGO_PKG_VERSION")), None)?;
        lua.scope(|scope| {
            let session = lua.create_table()?;
            session.raw_set(
                "list_tools",
                scope.create_function(|_, ()| {
                    let tools = requests.run(client.list_all_tools(), None)?;
                    serde_json::to_string(&tools).map_err(Error::external)
                })?,
            )?;
            session.raw_set(
                "call_tool",
                // A progress callback can raise through this function.
                scoped_call::raising(
                    lua,
                    scope.create_function(|_, (name, args): (String, String)| {
                        let result = requests
                            .call_tool_json(&client, &name, &args)
                            .and_then(|text| text.into_lua_multi(lua));
                        scoped_call::settle(lua, result)
                    })?,
                )?,
            )?;
            session.set_readonly(true);
            scoped_call::call(lua, &callback, session)
        })
    })();
    // Always finish transport shutdown before returning the callback's result.
    let shutdown = runtime
        .block_on(client.shutdown())
        .map_err(McpError::request);
    let value = result?;
    interrupt.check()?;
    shutdown?;
    Ok(value)
}

struct Progress {
    callback: Function,
    incoming: watch::Receiver<Option<ProgressParams>>,
    token: Arc<AtomicI64>,
}

struct Requests<'a> {
    lua: &'a Lua,
    runtime: &'a Runtime,
    interrupt: &'a InterruptHandle,
    timeout: Duration,
    next_progress_token: Cell<i64>,
    progress: RefCell<Option<Progress>>,
}

enum Event<T> {
    Ready(tower_mcp::Result<T>),
    Progress(ProgressParams),
    Stopped,
}

impl Requests<'_> {
    fn call_tool_json(&self, client: &McpClient, name: &str, args: &str) -> mlua::Result<String> {
        let args: Map<String, Json> =
            serde_json::from_str(args).map_err(|e| McpError::lua("invalid", e))?;
        let result = self.call_tool(client, name, Json::Object(args))?;
        if result
            .structured_content
            .as_ref()
            .is_some_and(|value| !value.is_object())
        {
            return Err(McpError::lua(
                "protocol",
                "tool structuredContent must be an object",
            ));
        }
        serde_json::to_string(&result).map_err(Error::external)
    }

    fn call_tool(
        &self,
        client: &McpClient,
        name: &str,
        args: Json,
    ) -> mlua::Result<CallToolResult> {
        let token = self.next_progress_token.get();
        if token == 0 {
            return self.run(client.call_tool(name, args), None);
        }
        self.next_progress_token.set(
            token
                .checked_add(1)
                .ok_or_else(|| McpError::lua("runtime", "MCP progress tokens exhausted"))?,
        );
        let params = serde_json::json!({
            "name": name, "arguments": args, "_meta": {"progressToken": token},
        });
        self.run(client.request("tools/call", &params), Some(token))
    }

    fn run<T>(
        &self,
        future: impl Future<Output = tower_mcp::Result<T>>,
        token: Option<i64>,
    ) -> mlua::Result<T> {
        let mut progress = self.progress.try_borrow_mut().map_err(|_| {
            McpError::lua(
                "busy",
                "a progress callback cannot reenter its MCP connection",
            )
        })?;
        let mut future = std::pin::pin!(future);
        let deadline = Instant::now()
            .checked_add(self.timeout)
            .ok_or_else(|| McpError::lua("invalid", "timeout is too large"))?;
        let inherits = InterruptHandle::active_deadline().is_some_and(|parent| parent <= deadline);
        let mut progress = progress.as_mut().zip(token).map(|(progress, token)| {
            progress.incoming.mark_unchanged();
            progress.token.store(token, Ordering::Relaxed);
            progress
        });
        let result = self.interrupt.run_until(deadline, || {
            let remaining = InterruptHandle::bound_wait(self.timeout);
            let end = tokio::time::Instant::now() + remaining;
            loop {
                self.interrupt.check()?;
                let event = self.runtime.block_on(async {
                    let progress = async {
                        match progress.as_mut() {
                            Some(progress) => {
                                progress.incoming.changed().await.ok()?;
                                progress.incoming.borrow_and_update().clone()
                            }
                            None => std::future::pending().await,
                        }
                    };
                    tokio::select! {
                        biased;
                        () = interrupted(self.interrupt) => Event::Stopped,
                        () = tokio::time::sleep_until(end) => Event::Stopped,
                        Some(event) = progress => Event::Progress(event),
                        result = &mut future => Event::Ready(result),
                    }
                });
                self.interrupt.check()?;
                match event {
                    Event::Ready(result) => return result.map_err(McpError::request),
                    Event::Progress(event) => {
                        let progress = progress.as_ref().expect("progress receiver");
                        scoped_call::call::<()>(
                            self.lua,
                            &progress.callback,
                            self.lua.to_value(&event)?,
                        )?;
                    }
                    Event::Stopped => return Err(Error::external(DeadlineExceeded)),
                }
            }
        });
        if let Some(progress) = progress {
            progress.token.store(0, Ordering::Relaxed);
        }
        match result {
            Err(error) if !inherits && error.downcast_ref::<DeadlineExceeded>().is_some() => {
                Err(McpError::lua("timeout", "MCP request timed out"))
            }
            other => other,
        }
    }
}

async fn interrupted(interrupt: &InterruptHandle) {
    while !interrupt.is_requested() {
        tokio::time::sleep(INTERRUPT_POLL).await;
    }
}

// A blocked pipe write owns the client's message loop. Bound writes so the
// loop can reach transport.close() when the caller times out or is interrupted.
struct BoundedTransport<T> {
    transport: T,
    interrupt: InterruptHandle,
    timeout: Duration,
}

#[async_trait::async_trait]
impl<T: ClientTransport> ClientTransport for BoundedTransport<T> {
    async fn send(&mut self, message: &str) -> tower_mcp::Result<()> {
        let timeout = InterruptHandle::bound_wait(self.timeout);
        tokio::select! {
            result = tokio::time::timeout(timeout, self.transport.send(message)) => {
                result.map_err(|_| tower_mcp::Error::Transport("MCP transport write timed out".into()))?
            }
            () = interrupted(&self.interrupt) => {
                Err(tower_mcp::Error::Transport("MCP transport write interrupted".into()))
            }
        }
    }

    async fn recv(&mut self) -> tower_mcp::Result<Option<String>> {
        self.transport.recv().await
    }

    fn is_connected(&self) -> bool {
        self.transport.is_connected()
    }

    async fn close(&mut self) -> tower_mcp::Result<()> {
        self.transport.close().await
    }

    async fn cancel_request(&mut self, id: &RequestId) -> tower_mcp::Result<()> {
        tokio::time::timeout(CLOSE_TIMEOUT, self.transport.cancel_request(id))
            .await
            .unwrap_or(Ok(()))
    }

    async fn reset_session(&mut self) {
        self.transport.reset_session().await;
    }

    async fn end_session(&mut self) {
        self.transport.end_session().await;
    }

    fn supports_session_recovery(&self) -> bool {
        self.transport.supports_session_recovery()
    }
}
