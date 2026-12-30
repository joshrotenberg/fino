use std::{
    cell::Cell,
    error::Error,
    ffi::{OsStr, OsString},
    fmt,
    fs::File,
    io::{self, Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use fino::mlua::{self, Function, Lua, LuaSerdeExt, Table, Value};
use rustix::fs::{self, CWD, FileType, Mode, OFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use tokio::{
    net::TcpListener,
    signal::unix::{SignalKind, signal},
    sync::{mpsc, oneshot},
    task::LocalSet,
};
use tower_mcp::{
    CallToolResult, HttpTransport, McpRouter, StdioTransport, ToolBuilder, extract::RawArgs,
};

use super::requests_help;

mod offline;
mod publish;

const USAGE: &str = "\
Usage: fino --mcp mcp serve [--http ADDRESS] --root DIRECTORY TOOL
       fino --mcp mcp serve [--http ADDRESS] [--root DIRECTORY] --artifact ARTIFACT
       fino --mcp mcp publish [--fs-read] TOOL -o ARTIFACT
       fino --mcp mcp inspect ARTIFACT
       fino --mcp mcp serve-offline --help";
const SERVE_USAGE: &str = "Usage: fino --mcp mcp serve [--http ADDRESS] --root DIRECTORY TOOL
       fino --mcp mcp serve [--http ADDRESS] [--root DIRECTORY] --artifact ARTIFACT";
const TOOL_DEADLINE: Duration = Duration::from_secs(5);
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Deserialize, Serialize, PartialEq)]
struct Definition {
    name: String,
    description: String,
    input: Json,
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<Json>,
}

impl Definition {
    fn read(lua: &Lua, module: &Table) -> Result<(Self, Function), Box<dyn Error>> {
        let definition: Self = lua.from_value(module.raw_get("tool")?)?;
        let handler = module.raw_get("run")?;
        tower_mcp::tool::check_schema(&definition.input)
            .map_err(|e| format!("tool input schema: {e}"))?;
        if let Some(output) = &definition.output {
            tower_mcp::tool::check_schema(output)
                .map_err(|e| format!("tool output schema: {e}"))?;
        }
        Ok((definition, handler))
    }
}

struct Call {
    args: Json,
    reply: oneshot::Sender<CallToolResult>,
}

enum Entrypoint<'a> {
    Source(&'a Path),
    Artifact(Box<publish::Artifact>),
}

#[derive(Debug)]
struct MissingRoot {
    path: PathBuf,
    cause: rustix::io::Errno,
}

impl fmt::Display for MissingRoot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "cannot open --root {}: {}",
            self.path.display(),
            self.cause
        )
    }
}

impl Error for MissingRoot {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.cause)
    }
}

pub(super) fn run(args: &[OsString]) -> Result<(), Box<dyn Error>> {
    if requests_help(args) {
        writeln!(io::stdout().lock(), "{USAGE}")?;
        return Ok(());
    }
    let Some((command, args)) = args.split_first() else {
        return Err(USAGE.into());
    };
    if command == "publish" {
        return publish::run(args);
    }
    if command == "serve-offline" {
        return offline::run(args);
    }
    if command == "inspect" {
        return publish::inspect(args);
    }
    if command != "serve" {
        return Err(USAGE.into());
    }
    if requests_help(args) {
        writeln!(io::stdout().lock(), "{SERVE_USAGE}")?;
        return Ok(());
    }
    let (http, args) = match args {
        [flag, address, rest @ ..] if flag == "--http" => {
            let address = address
                .to_str()
                .and_then(|address| address.parse::<SocketAddr>().ok())
                .filter(|address| address.ip().is_loopback())
                .ok_or("--http expects a loopback IP address and port, such as 127.0.0.1:0")?;
            (Some(address), rest)
        }
        args => (None, args),
    };
    let (root, args) = match args {
        [flag, directory, rest @ ..] if flag == "--root" => (Some(Path::new(directory)), rest),
        args => (None, args),
    };
    let (entry, root) = match args {
        [flag, artifact] if flag == "--artifact" => {
            let artifact = publish::Artifact::read(Path::new(artifact))?;
            let root = artifact.resolve_root(root)?;
            (Entrypoint::Artifact(Box::new(artifact)), root)
        }
        [tool] if root.is_some() => (Entrypoint::Source(Path::new(tool)), root),
        _ => return Err(SERVE_USAGE.into()),
    };

    let directory = root
        .map(|path| {
            fs::openat(
                CWD,
                path,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map(File::from)
            .map_err(|cause| -> Box<dyn Error> {
                match (&entry, cause) {
                    (Entrypoint::Source(_), rustix::io::Errno::NOENT) => Box::new(MissingRoot {
                        path: path.to_path_buf(),
                        cause,
                    }),
                    _ => Box::new(cause),
                }
            })
        })
        .transpose()?;
    // Keep stdout for protocol frames or HTTP endpoint discovery.
    let mut protocol_out = super::cli_output::reserve_stdout()?;
    let lua = Lua::new();
    // A tool sees the same read-only builtins here as under `fino tool.luau`.
    // No call can change a library or the metatable that strings share, and
    // the builtins' names in the global table are put back after each call.
    fino::freeze_builtins(&lua)?;
    let deadline = Rc::new(Cell::new(None::<Instant>));
    let vm_deadline = deadline.clone();
    lua.set_interrupt(move |_| {
        if vm_deadline.get().is_some_and(|end| Instant::now() >= end) {
            return Err(mlua::Error::runtime("MCP tool execution timed out"));
        }
        Ok(mlua::VmState::Continue)
    });
    let ctx = lua.create_table()?;
    if let Some(directory) = directory {
        ctx.raw_set(
            "fs",
            fino::filesystem(&lua, move |name| read_file(&directory, name))?,
        )?;
    }
    deadline.set(Some(Instant::now() + TOOL_DEADLINE));
    let (definition, handler) = match entry {
        Entrypoint::Artifact(artifact) => artifact.load(&lua)?,
        Entrypoint::Source(path) => Definition::read(&lua, &fino::load_module(&lua, path)?)?,
    };
    deadline.set(None);
    let mut builder = ToolBuilder::try_new(definition.name)?
        .description(definition.description)
        .input_schema(definition.input);
    if let Some(output) = definition.output {
        builder = builder.output_schema(output);
    }

    let (tx, mut rx) = mpsc::channel::<Call>(8);
    let tool = builder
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
                let args = fino::json_to_luau(&lua, call.args)?;
                let output: Value = handler.call((args, &ctx))?;
                let output: Json = serde_json::from_slice(&fino::encode_json(&lua, output)?)
                    .map_err(mlua::Error::external)?;
                if !output.is_object() {
                    return Err(mlua::Error::runtime("tool result must be an object"));
                }
                Ok(output)
            })();
            // Also after a call that failed part of the way through.
            let result = fino::restore_builtins(&lua).and(result);
            deadline.set(None);
            let result = match result {
                Ok(value) => CallToolResult::json(value),
                Err(error) => {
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
    local.block_on(&runtime, async move {
        if let Some(address) = http {
            let listener = TcpListener::bind(address).await?;
            let address = listener.local_addr()?;
            let mut interrupt = signal(SignalKind::interrupt())?;
            let app = HttpTransport::new(router)
                .allowed_hosts(vec![address.to_string()])
                .require_sessions()
                .sse_responses(true)
                .into_router_at("/mcp");
            writeln!(protocol_out, "http://{address}/mcp")?;
            protocol_out.flush()?;
            tokio::select! {
                result = axum::serve(listener, app) => result?,
                _ = interrupt.recv() => {}
            }
        } else {
            StdioTransport::new(router)
                .run_with_streams(tokio::io::stdin(), tokio::fs::File::from_std(protocol_out))
                .await?;
        }
        Ok::<(), Box<dyn Error>>(())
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
