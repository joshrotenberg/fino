use std::{
    collections::HashSet,
    error::Error,
    ffi::{OsStr, OsString},
    fmt,
    fs::File,
    io::{self, Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};

use fino::mlua::{Function, Lua, LuaSerdeExt, Table, Value};
use rustix::fs::{self, CWD, FileType, Mode, OFlags};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::Value as Json;
use tokio::{
    net::TcpListener,
    signal::unix::{SignalKind, signal},
};
use tower_mcp::{HttpTransport, McpRouter, StdioTransport};

use super::requests_help;

mod offline;
mod publish;
mod worker;

const USAGE: &str = "\
Usage: fino --mcp mcp serve [--http ADDRESS] --root DIRECTORY TOOL [TOOL ...]
       fino --mcp mcp serve [--http ADDRESS] [--root DIRECTORY] --artifact ARTIFACT
       fino --mcp mcp publish [--fs-read] TOOL -o ARTIFACT
       fino --mcp mcp inspect ARTIFACT
       fino --mcp mcp serve-offline --help";
const SERVE_USAGE: &str =
    "Usage: fino --mcp mcp serve [--http ADDRESS] --root DIRECTORY TOOL [TOOL ...]
       fino --mcp mcp serve [--http ADDRESS] [--root DIRECTORY] --artifact ARTIFACT";
const TOOL_DEADLINE: Duration = Duration::from_secs(5);
const MAX_TIMEOUT: Duration = Duration::from_secs(1800);
const STDIO_DRAIN_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Deserialize, Serialize, PartialEq)]
struct Definition {
    name: String,
    description: String,
    input: Json,
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timeout: Option<f64>,
    // The name that took milliseconds. Read only to report it.
    #[serde(default, rename = "timeout_ms", skip_serializing)]
    replaced_timeout: Option<IgnoredAny>,
}

impl Definition {
    fn read(lua: &Lua, module: &Table) -> Result<(Self, Function), Box<dyn Error>> {
        Self::read_with_timeout(lua, module, true)
    }

    fn read_with_timeout(
        lua: &Lua,
        module: &Table,
        honor_timeout: bool,
    ) -> Result<(Self, Function), Box<dyn Error>> {
        let mut tool: Table = module.raw_get("tool")?;
        if !honor_timeout {
            // Earlier version-one manifests did not record timeout metadata.
            let legacy = lua.create_table()?;
            for field in ["name", "description", "input", "output"] {
                legacy.raw_set(field, tool.raw_get::<Value>(field)?)?;
            }
            tool = legacy;
        }
        let definition: Self = lua.from_value(Value::Table(tool))?;
        let handler = module.raw_get("run")?;
        if definition.replaced_timeout.is_some() {
            return Err("tool timeout_ms was replaced by timeout, in seconds".into());
        }
        if definition.timeout.is_some_and(|seconds| {
            !Duration::try_from_secs_f64(seconds)
                .is_ok_and(|timeout| !timeout.is_zero() && timeout <= MAX_TIMEOUT)
        }) {
            return Err(format!(
                "tool timeout must be a number of seconds greater than 0 and at most {}",
                MAX_TIMEOUT.as_secs()
            )
            .into());
        }
        tower_mcp::tool::check_schema(&definition.input)
            .map_err(|e| format!("tool input schema: {e}"))?;
        if let Some(output) = &definition.output {
            tower_mcp::tool::check_schema(output)
                .map_err(|e| format!("tool output schema: {e}"))?;
        }
        Ok((definition, handler))
    }

    fn call_deadline(&self) -> Duration {
        self.timeout.map_or(TOOL_DEADLINE, Duration::from_secs_f64)
    }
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
        writeln!(crate::cli_stdout::stdout(), "{USAGE}")?;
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
        writeln!(crate::cli_stdout::stdout(), "{SERVE_USAGE}")?;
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
    let (entries, root) = match args {
        [flag, artifact] if flag == "--artifact" => {
            let artifact = publish::Artifact::read(Path::new(artifact))?;
            let root = artifact.resolve_root(root)?;
            (vec![Entrypoint::Artifact(Box::new(artifact))], root)
        }
        [flag, ..] if flag == "--artifact" => return Err(SERVE_USAGE.into()),
        [_, ..] if root.is_some() => (
            args.iter()
                .map(|tool| Entrypoint::Source(Path::new(tool)))
                .collect(),
            root,
        ),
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
                match (entries.first(), cause) {
                    (Some(Entrypoint::Source(_)), rustix::io::Errno::NOENT) => {
                        Box::new(MissingRoot {
                            path: path.to_path_buf(),
                            cause,
                        })
                    }
                    _ => Box::new(cause),
                }
            })
        })
        .transpose()?;
    // Keep stdout for protocol frames or HTTP endpoint discovery.
    let protocol_out = super::cli_output::reserve_stdout()?;
    let directory = directory.map(Arc::new);
    thread::scope(|scope| {
        let mut router = McpRouter::new().server_info("fino", env!("CARGO_PKG_VERSION"));
        let mut names = HashSet::new();
        for entry in entries {
            let (name, tool) = worker::start(scope, entry, directory.clone())?;
            if !names.insert(name.clone()) {
                return Err(format!("duplicate MCP tool name: {name}").into());
            }
            router = router.tool(tool);
        }
        serve(router, http, protocol_out)
    })
}

fn serve(
    router: McpRouter,
    http: Option<SocketAddr>,
    mut protocol_out: File,
) -> Result<(), Box<dyn Error>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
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
                .drain_timeout(STDIO_DRAIN_TIMEOUT)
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
