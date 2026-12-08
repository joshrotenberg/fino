use std::{cell::Cell, ffi::OsString, future::Future, rc::Rc, time::Duration};

use mlua::{Error, Function, Lua, LuaSerdeExt, Value};
use serde::Deserialize;
use tokio::runtime::{Builder, Runtime};
use tower_mcp::client::{McpClient, StdioClientTransport};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StdioOptions {
    command: String,
    args: Vec<String>,
}

pub(super) fn run_script(
    source: super::Program<'_>,
    argv: &[OsString],
    aliases: &fino::ModuleAliases,
    result_file: Option<std::fs::File>,
) -> mlua::Result<u8> {
    let runtime = Builder::new_current_thread().enable_all().build()?;
    let lua = Lua::new();
    aliases.install(&lua)?;
    fino::install_print(&lua)?;
    let print: Function = lua.globals().get("print")?;

    let provider = lua.create_table()?;
    provider.set(
        "with_stdio",
        lua.create_function(move |lua, (options, callback): (Value, Function)| {
            with_stdio(lua, &runtime, lua.from_value(options)?, callback)
        })?,
    )?;
    let ctx = lua.create_table()?;
    ctx.set("mcp", provider)?;
    #[cfg(feature = "smol")]
    let smol = std::sync::Arc::new(crate::smol::Local::default());
    #[cfg(feature = "smol")]
    ctx.set("smol", smol.provider(&lua)?)?;
    ctx.set("io", fino::standard_io(&lua)?)?;
    let exit_code = Rc::new(Cell::new(0));
    let status = exit_code.clone();
    ctx.set(
        "set_exit_code",
        lua.create_function(move |_, code: u8| {
            status.set(code);
            Ok(())
        })?,
    )?;
    let args = lua.create_table()?;
    for (index, value) in argv.iter().enumerate() {
        args.raw_set(
            index + 1,
            value
                .to_str()
                .ok_or_else(|| Error::runtime("expected a UTF-8 script argument"))?,
        )?;
    }
    let mut arguments = Value::Table(args);
    let entry: Function = match source {
        super::Program::Export(path, member, fields) => {
            arguments = lua.to_value(fields)?;
            fino::load_module(&lua, path)?.raw_get(member)?
        }
        super::Program::Inline(lang, text) => fino::load_inline(&lua, lang, text)?,
        super::Program::File(path) => match fino::load_entry(&lua, path)? {
            fino::Entry::Module(exports) => exports.get("main")?,
            fino::Entry::Script(chunk) => chunk,
        },
    };
    let evaluate = || entry.call::<Value>((ctx, arguments));
    #[cfg(feature = "smol")]
    let result = smol.run(evaluate);
    #[cfg(not(feature = "smol"))]
    let result = evaluate();
    let output = result.map_err(|e| fino::remap_runtime_error(&lua, e))?;
    if !output.is_nil() {
        print.call::<()>(&output)?;
    }
    if let Some(file) = result_file {
        let value: serde_json::Value = lua.from_value(output)?;
        serde_json::to_writer(file, &value).map_err(Error::external)?;
    }
    Ok(exit_code.get())
}

fn request<T>(rt: &Runtime, future: impl Future<Output = tower_mcp::Result<T>>) -> mlua::Result<T> {
    rt.block_on(async { tokio::time::timeout(Duration::from_secs(10), future).await })
        .map_err(|_| Error::runtime("MCP request timed out"))?
        .map_err(Error::external)
}

fn with_stdio(
    lua: &Lua,
    rt: &Runtime,
    options: StdioOptions,
    callback: Function,
) -> mlua::Result<Value> {
    let args: Vec<_> = options.args.iter().map(String::as_str).collect();
    let transport = request(rt, StdioClientTransport::spawn(&options.command, &args))?;
    let client = request(rt, McpClient::connect(transport))?;
    let result = (|| {
        request(
            rt,
            client.initialize("fino-mcp-playground", env!("CARGO_PKG_VERSION")),
        )?;
        // A script can hold on to this table, but its methods expire as soon as the callback exits.
        lua.scope(|scope| {
            let session = lua.create_table()?;
            session.set(
                "list_tools",
                scope.create_function(|_, ()| {
                    let tools = request(rt, client.list_all_tools())?;
                    serde_json::to_string(&tools).map_err(Error::external)
                })?,
            )?;
            session.set(
                "call_tool",
                scope.create_function(|_, (name, args): (String, String)| {
                    let arguments = serde_json::from_str(&args).map_err(Error::external)?;
                    let result = request(rt, client.call_tool(&name, arguments))?;
                    serde_json::to_string(&result).map_err(Error::external)
                })?,
            )?;
            callback.call(session)
        })
    })();
    let shutdown = rt.block_on(client.shutdown()).map_err(Error::external);
    let value = result?;
    shutdown?;
    Ok(value)
}
