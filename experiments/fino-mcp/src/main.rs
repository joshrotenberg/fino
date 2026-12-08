mod catalog;
mod client;
mod code_mode;
mod publication;
#[cfg(feature = "smol")]
mod smol;

const RESOURCE_ROOT: &str = match option_env!("FINO_PLAYGROUND_RESOURCE_ROOT") {
    Some(path) => path,
    None => env!("CARGO_MANIFEST_DIR"),
};

use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Read},
    path::Path,
    process::ExitCode,
    thread,
};

use mlua::{Function, Lua, LuaSerdeExt, Table, Value};
use rustix::fs::{self, CWD, FileType, Mode, OFlags};
use serde::Deserialize;
use serde_json::Value as Json;
use tokio::sync::{mpsc, oneshot};
use tower_mcp::extract::RawArgs;
use tower_mcp::{CallToolResult, McpRouter, StdioTransport, Tool, ToolBuilder};

const ENTRIES: [&str; 2] = ["file-summary.clj", "file-summary.luau"];
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Deserialize)]
struct Definition {
    name: String,
    description: String,
    input: Json,
    output: Json,
}

struct Call {
    index: usize,
    args: Json,
    reply: oneshot::Sender<CallToolResult>,
}

fn main() -> ExitCode {
    match dispatch() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

const USAGE: &str = "usage: fino [check] [--lang fino|luau] -e SOURCE [ARG ...] | fino [check|run] FILE [ARG ...] | fino mcp serve --root DIRECTORY | fino mcp code --workspace DIRECTORY [--smol-pack FILE]";

enum Program<'a> {
    File(&'a Path),
    Inline(fino::InlineLanguage, &'a str),
    Export(&'a Path, &'a str, &'a serde_json::Map<String, Json>),
}

fn program(args: &[OsString]) -> Result<(Program<'_>, &[OsString]), &'static str> {
    let (language, args) = match args {
        [lang, value, rest @ ..] if lang == "--lang" => {
            let language = match value.to_str() {
                Some("luau") => fino::InlineLanguage::Luau,
                Some("fino") => fino::InlineLanguage::Fino,
                _ => return Err("expected --lang fino or --lang luau"),
            };
            if rest.first().is_none_or(|arg| arg != "-e") {
                return Err(USAGE);
            }
            (language, rest)
        }
        _ => (fino::InlineLanguage::Fino, args),
    };
    match args {
        [flag, source, rest @ ..] if flag == "-e" => Ok((
            Program::Inline(
                language,
                source.to_str().ok_or("expected UTF-8 inline source")?,
            ),
            rest,
        )),
        [file, rest @ ..] if !file.as_encoded_bytes().starts_with(b"-") => {
            Ok((Program::File(Path::new(file)), rest))
        }
        _ => Err(USAGE),
    }
}

fn dispatch() -> Result<u8, Box<dyn std::error::Error>> {
    let mut aliases = fino::ModuleAliases::default();
    aliases.register(
        "@fino/mcp",
        &Path::new(RESOURCE_ROOT).join("clients/fino/mcp.luau"),
    )?;
    #[cfg(feature = "smol")]
    aliases.register(
        "@fino/smol",
        &Path::new(RESOURCE_ROOT).join("clients/fino/smol.luau"),
    )?;
    catalog::register(&mut aliases)?;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (checking, args) = match args.as_slice() {
        [mcp, code, flag, workspace, rest @ ..]
            if mcp == "mcp" && code == "code" && flag == "--workspace" =>
        {
            let pack = match rest {
                [] => None,
                [flag, file] if flag == "--smol-pack" => Some(Path::new(file)),
                _ => return Err(USAGE.into()),
            };
            code_mode::serve(Path::new(workspace), &aliases, pack)?;
            return Ok(0);
        }
        [worker, reply, module @ ..] if worker == "--code-worker" && module.len() <= 1 => {
            return code_mode::worker(Path::new(reply), module.first().map(Path::new), &aliases);
        }
        [mcp, serve, flag, root] if mcp == "mcp" && serve == "serve" && flag == "--root" => {
            serve_stdio(Path::new(root), aliases)?;
            return Ok(0);
        }
        [cmd, rest @ ..] if cmd == "check" || cmd == "run" => (cmd == "check", rest),
        other => (false, other),
    };
    let (source, argv) = program(args)?;
    if checking {
        if !argv.is_empty() {
            return Err(USAGE.into());
        }
        match source {
            Program::File(path) | Program::Export(path, ..) => aliases.check_file(path)?,
            Program::Inline(lang, text) => aliases.check_inline(lang, text)?,
        }
        return Ok(0);
    }
    Ok(client::run_script(source, argv, &aliases, None)?)
}

#[tokio::main(flavor = "current_thread")]
async fn serve_stdio(
    root: &Path,
    aliases: fino::ModuleAliases,
) -> Result<(), Box<dyn std::error::Error>> {
    let directory = File::from(fs::openat(
        CWD,
        root,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    let (tx, rx) = mpsc::channel(8);
    let (ready, definitions) = oneshot::channel();
    let worker = thread::spawn(move || serve_tools(directory, rx, ready, aliases));

    let definitions = definitions.await?.map_err(io::Error::other)?;
    let mut router = McpRouter::new().server_info("fino-mcp-playground", "0.1.0");
    for (index, definition) in definitions.into_iter().enumerate() {
        router = router.tool(register(definition, index, tx.clone())?);
    }
    drop(tx);
    let mut transport = StdioTransport::new(router);
    let served = transport.run().await;
    drop(transport);
    worker
        .join()
        .map_err(|_| io::Error::other("Fino VM thread panicked"))?;
    served?;
    Ok(())
}

fn register(
    definition: Definition,
    index: usize,
    tx: mpsc::Sender<Call>,
) -> tower_mcp::Result<Tool> {
    let tool = ToolBuilder::try_new(definition.name)?
        .description(definition.description)
        .input_schema(definition.input)
        .output_schema(definition.output)
        .read_only_safe()
        .extractor_handler((), move |RawArgs(args): RawArgs| {
            let tx = tx.clone();
            async move {
                let (reply, response) = oneshot::channel();
                if tx.send(Call { index, args, reply }).await.is_err() {
                    return Ok(CallToolResult::error("Fino VM is unavailable"));
                }
                Ok(response
                    .await
                    .unwrap_or_else(|_| CallToolResult::error("Fino VM dropped the call")))
            }
        })
        .build();
    Ok(tool)
}

fn serve_tools(
    root: File,
    mut calls: mpsc::Receiver<Call>,
    ready: oneshot::Sender<Result<Vec<Definition>, String>>,
    aliases: fino::ModuleAliases,
) {
    let lua = Lua::new();
    let (ctx, definitions, functions) =
        match aliases.install(&lua).and_then(|()| prepare(&lua, root)) {
            Ok(prepared) => prepared,
            Err(error) => {
                let _ = ready.send(Err(error.to_string()));
                return;
            }
        };
    if ready.send(Ok(definitions)).is_err() {
        return;
    }
    while let Some(call) = calls.blocking_recv() {
        if call.reply.is_closed() {
            continue;
        }
        let respond = || {
            let args = lua.to_value(&call.args)?;
            let output: Value = functions[call.index].call((args, &ctx))?;
            lua.from_value::<Json>(output)
        };
        let result = match respond() {
            Ok(value) => CallToolResult::json(value),
            Err(error) => CallToolResult::error(fino::remap_runtime_error(&lua, error).to_string()),
        };
        let _ = call.reply.send(result);
    }
}

fn prepare(lua: &Lua, directory: File) -> mlua::Result<(Table, Vec<Definition>, Vec<Function>)> {
    let ctx = lua.create_table()?;
    ctx.raw_set(
        "fs",
        fino::filesystem(lua, move |name| read_file(&directory, name))?,
    )?;
    let tools = Path::new(RESOURCE_ROOT).join("tools");
    let mut definitions = Vec::with_capacity(ENTRIES.len());
    let mut functions = Vec::with_capacity(ENTRIES.len());
    for entry in ENTRIES {
        let module = fino::load_module(lua, &tools.join(entry))?;
        definitions.push(lua.from_value(module.raw_get("tool")?)?);
        functions.push(module.raw_get("run")?);
    }
    Ok((ctx, definitions, functions))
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
