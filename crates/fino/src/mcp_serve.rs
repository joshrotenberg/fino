use std::{
    cell::Cell,
    error::Error,
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Read, Write},
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

use fino::mlua::{self, Function, Lua, LuaSerdeExt, Value};
use rustix::{
    fs::{self, CWD, FileType, Mode, OFlags},
    io::fcntl_dupfd_cloexec,
    stdio::dup2_stdout,
};
use serde::Deserialize;
use serde_json::Value as Json;
use tokio::{
    sync::{mpsc, oneshot},
    task::LocalSet,
};
use tower_mcp::{CallToolResult, McpRouter, StdioTransport, ToolBuilder, extract::RawArgs};

const USAGE: &str = "Usage: fino --mcp mcp serve --root DIRECTORY TOOL";
const TOOL_DEADLINE: Duration = Duration::from_secs(5);
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Deserialize)]
struct Definition {
    name: String,
    description: String,
    input: Json,
    output: Json,
}

struct Call {
    args: Json,
    reply: oneshot::Sender<CallToolResult>,
}

pub(super) fn run(args: &[OsString]) -> Result<(), Box<dyn Error>> {
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        writeln!(io::stdout().lock(), "{USAGE}")?;
        return Ok(());
    }
    let [serve, flag, directory, path] = args else {
        return Err(USAGE.into());
    };
    if serve != "serve" || flag != "--root" {
        return Err(USAGE.into());
    }

    let directory = File::from(fs::openat(
        CWD,
        Path::new(directory),
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    // Keep the original stdout for protocol frames. Output from both the
    // tool's VM and compiler-created macro VMs goes to stderr.
    let protocol_out = File::from(fcntl_dupfd_cloexec(io::stdout(), 3)?);
    dup2_stdout(io::stderr())?;
    let lua = Lua::new();
    let deadline = Rc::new(Cell::new(None::<Instant>));
    let vm_deadline = deadline.clone();
    lua.set_interrupt(move |_| {
        if vm_deadline.get().is_some_and(|end| Instant::now() >= end) {
            return Err(mlua::Error::runtime("MCP tool execution timed out"));
        }
        Ok(mlua::VmState::Continue)
    });
    let ctx = lua.create_table()?;
    ctx.raw_set(
        "fs",
        fino::filesystem(&lua, move |name| read_file(&directory, name))?,
    )?;
    let module = fino::load_module(&lua, Path::new(path))?;
    let definition: Definition = lua.from_value(module.raw_get("tool")?)?;
    let handler: Function = module.raw_get("run")?;
    tower_mcp::tool::check_schema(&definition.input)
        .map_err(|e| format!("tool input schema: {e}"))?;
    tower_mcp::tool::check_schema(&definition.output)
        .map_err(|e| format!("tool output schema: {e}"))?;

    let (tx, mut rx) = mpsc::channel::<Call>(8);
    let tool = ToolBuilder::try_new(definition.name)?
        .description(definition.description)
        .input_schema(definition.input)
        .output_schema(definition.output)
        .extractor_handler((), move |RawArgs(args): RawArgs| {
            let tx = tx.clone();
            async move {
                let (reply, response) = oneshot::channel();
                if tx.send(Call { args, reply }).await.is_err() {
                    return Ok(CallToolResult::error("Fino tool handler is unavailable"));
                }
                Ok(response.await.unwrap_or_else(|_| {
                    CallToolResult::error("Fino tool handler dropped the call")
                }))
            }
        })
        .build();
    let router = McpRouter::new()
        .server_info("fino", env!("CARGO_PKG_VERSION"))
        .tool(tool);

    let local = LocalSet::new();
    local.spawn_local(async move {
        while let Some(call) = rx.recv().await {
            if call.reply.is_closed() {
                continue;
            }
            deadline.set(Some(Instant::now() + TOOL_DEADLINE));
            let result = (|| {
                let args = lua.to_value(&call.args)?;
                let output: Value = handler.call((args, &ctx))?;
                lua.from_value::<Json>(output)
            })();
            deadline.set(None);
            let result = match result {
                Ok(value) => CallToolResult::json(value),
                Err(error) => {
                    let error = fino::remap_runtime_error(&lua, error);
                    let _ = writeln!(io::stderr().lock(), "{error}");
                    CallToolResult::error("tool execution failed, see server stderr")
                }
            };
            let _ = call.reply.send(result);
        }
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    local.block_on(&runtime, async {
        StdioTransport::new(router)
            .run_with_streams(tokio::io::stdin(), tokio::fs::File::from_std(protocol_out))
            .await
    })?;
    Ok(())
}

fn read_file(directory: &File, name: &str) -> io::Result<Vec<u8>> {
    if Path::new(name).file_name() != Some(OsStr::new(name)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected one filename without a path",
        ));
    }
    let file = File::from(fs::openat(
        directory,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    if FileType::from_raw_mode(fs::fstat(&file)?.st_mode) != FileType::RegularFile {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file",
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file exceeds 1 MiB",
        ));
    }
    Ok(bytes)
}
