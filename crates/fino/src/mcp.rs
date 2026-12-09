//! Opt-in, callback-scoped MCP sessions over child process stdio.
use std::{future::Future, path::Path, time::Duration};

use mlua::{Error, Function, Lua, Table, Value};
use serde_json::{Map, Value as Json};
use tokio::{process::Command, runtime::Runtime};
use tower_mcp::client::{ClientTransport, McpClient, StdioClientTransport};

use crate::{InlineLanguage, InterruptHandle, Namespaces, check, namespaces::McpEnabled};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const CLOSE_TIMEOUT: Duration = Duration::from_millis(500);

/// Enable `@fino/mcp` for modules subsequently loaded in this VM and add
/// the provider to `ctx.mcp`. Call before loading the entry point. This is
/// a synchronous provider. In a Tokio host, drive the VM on a dedicated thread
/// outside the async runtime. Use the same interrupt handle to run the script.
pub fn install(lua: &Lua, ctx: &Table, interrupt: InterruptHandle) -> mlua::Result<()> {
    let provider = lua.create_table()?;
    provider.raw_set(
        "with_stdio",
        lua.create_function(move |lua, (options, callback): (Table, Function)| {
            interrupt.run(|| with_stdio(lua, &interrupt, options, callback))
        })?,
    )?;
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
    callback: Function,
) -> mlua::Result<Value> {
    if tokio::runtime::Handle::try_current().is_ok() {
        return Err(Error::runtime(
            "MCP requires running the Fino VM on a thread outside the async runtime",
        ));
    }
    let mut command = Command::new(options.raw_get::<String>("command")?);
    command.args(options.raw_get::<Vec<String>>("args")?);
    #[cfg(unix)]
    command.process_group(0);

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    interrupt.check()?;
    let client = runtime
        .block_on(async {
            let transport = StdioClientTransport::spawn_command(&mut command)
                .await?
                .close_timeout(CLOSE_TIMEOUT)
                .process_group_shutdown(cfg!(unix));
            McpClient::connect(Stdio {
                transport,
                interrupt: interrupt.clone(),
            })
            .await
        })
        .map_err(Error::external)?;

    let result = (|| {
        request(
            &runtime,
            interrupt,
            client.initialize("fino", env!("CARGO_PKG_VERSION")),
        )?;
        lua.scope(|scope| {
            let session = lua.create_table()?;
            session.raw_set(
                "list_tools",
                scope.create_function(|_, ()| {
                    let tools = request(&runtime, interrupt, client.list_all_tools())?;
                    serde_json::to_string(&tools).map_err(Error::external)
                })?,
            )?;
            session.raw_set(
                "call_tool",
                scope.create_function(|_, (name, args): (String, String)| {
                    let args: Map<String, Json> =
                        serde_json::from_str(&args).map_err(Error::external)?;
                    let result = request(
                        &runtime,
                        interrupt,
                        client.call_tool(&name, Json::Object(args)),
                    )?;
                    serde_json::to_string(&result).map_err(Error::external)
                })?,
            )?;
            callback.call(session)
        })
    })();
    // Always finish transport shutdown before returning the callback's result.
    let shutdown = runtime.block_on(client.shutdown()).map_err(Error::external);
    let value = result?;
    shutdown?;
    Ok(value)
}

fn request<T>(
    runtime: &Runtime,
    interrupt: &InterruptHandle,
    future: impl Future<Output = tower_mcp::Result<T>>,
) -> mlua::Result<T> {
    interrupt.check()?;
    let result = runtime.block_on(async {
        tokio::select! {
            result = tokio::time::timeout(REQUEST_TIMEOUT, future) => Some(result),
            () = interrupted(interrupt) => None,
        }
    });
    interrupt.check()?;
    result
        .ok_or_else(|| Error::external(crate::Interrupted))?
        .map_err(|_| Error::runtime("MCP request timed out"))?
        .map_err(Error::external)
}

async fn interrupted(interrupt: &InterruptHandle) {
    while !interrupt.is_requested() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

// A blocked pipe write owns the client's message loop. Bound writes so the
// loop can reach transport.close() when the caller times out or is interrupted.
struct Stdio {
    transport: StdioClientTransport,
    interrupt: InterruptHandle,
}

#[async_trait::async_trait]
impl ClientTransport for Stdio {
    async fn send(&mut self, message: &str) -> tower_mcp::Result<()> {
        tokio::select! {
            result = tokio::time::timeout(REQUEST_TIMEOUT, self.transport.send(message)) => {
                result.map_err(|_| tower_mcp::Error::Transport("MCP stdio write timed out".into()))?
            }
            () = interrupted(&self.interrupt) => {
                Err(tower_mcp::Error::Transport("MCP stdio write interrupted".into()))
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
}
