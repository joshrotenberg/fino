//! Runs and checks one Luau file inside a WebAssembly module. `web/fino.mjs`
//! calls `fino_run`. The files are in Emscripten's in-memory file system, so
//! `ctx.fs` is the provider that the `fino` command uses.
use std::{
    collections::BTreeMap,
    error::Error,
    ffi::{CStr, c_char},
    io::{self, BufRead, Read, Write},
    path::Path,
    time::{Duration, Instant},
};

use fino::{
    Entry, InterruptHandle, Namespaces, ScriptExit,
    mlua::{self, Function, Lua, LuaString, MultiValue, Table, Value},
};
use serde::Deserialize;

/// What Luau values of one run may take. The module as a whole gets more, so
/// that a script meets Luau's own `not enough memory` error first.
const MEMORY_LIMIT: usize = 256 * 1024 * 1024;

#[derive(Deserialize)]
struct Request {
    path: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    /// In seconds.
    timeout: f64,
    /// Type-check the file and its imports in place of a run.
    #[serde(default)]
    check: bool,
}

/// Runs or checks a file and returns its exit status. Output goes to stdout
/// and stderr. `request` is the JSON text of a [`Request`].
///
/// # Safety
/// `request` must be a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fino_run(request: *const c_char) -> i32 {
    // SAFETY: the caller passes a NUL-terminated string.
    let request = unsafe { CStr::from_ptr(request) };
    let status = match serde_json::from_slice(request.to_bytes()) {
        Ok(request) => run(request),
        Err(error) => {
            eprintln!("invalid request: {error}");
            1
        }
    };
    let _ = io::stdout().flush();
    status
}

/// The same reports and statuses as `run_cli` in the `fino` command.
fn run(request: Request) -> i32 {
    let Err(error) = execute(request) else {
        return 0;
    };
    let exit = error
        .downcast_ref::<mlua::Error>()
        .and_then(ScriptExit::from_error);
    let Some(exit) = exit else {
        eprintln!("{error}");
        return 1;
    };
    let _ = io::stdout().flush();
    if let Some(message) = exit.message() {
        let mut stderr = io::stderr().lock();
        let _ = stderr.write_all(message);
        if !message.ends_with(b"\n") {
            let _ = stderr.write_all(b"\n");
        }
    }
    exit.status().into()
}

fn execute(request: Request) -> Result<(), Box<dyn Error>> {
    if request.check {
        fino::check_file_with_namespaces(Path::new(&request.path), Namespaces::default())?;
        return Ok(());
    }
    let timeout = Duration::try_from_secs_f64(request.timeout)?;
    let lua = Lua::new();
    lua.set_memory_limit(MEMORY_LIMIT)?;
    lua.set_compiler(fino::standard_module_compiler());
    fino::freeze_builtins(&lua)?;
    fino::shorten_caught_errors(&lua)?;
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    fino::use_prebuilt_standard_modules(&lua);
    install_print(&lua)?;
    let ctx = context(&lua, &interrupt, request.env)?;
    let argv = lua.create_sequence_from(request.args)?;
    let path = Path::new(&request.path);
    interrupt.run_until(Instant::now() + timeout, || {
        let Some(file) = fino::load_file_for_run(&lua, path, &ctx, &argv)? else {
            return Ok(());
        };
        let function = match file.entry {
            Entry::Script(chunk) => chunk,
            Entry::Module(exports) => {
                exports
                    .raw_get::<Option<Function>>("main")?
                    .ok_or_else(|| {
                        mlua::Error::runtime(format!("{}: missing function \"main\"", request.path))
                    })?
            }
        };
        let value: Value = fino::call(&lua, &function, (&ctx, &argv))?;
        if file.print_result && !value.is_nil() {
            let print: Function = lua.globals().get("print")?;
            print.call::<()>(value)?;
        }
        Ok(())
    })?;
    Ok(())
}

fn context(
    lua: &Lua,
    interrupt: &InterruptHandle,
    env: BTreeMap<String, String>,
) -> mlua::Result<Table> {
    let ctx = fino::standard_context(lua, interrupt.clone())?;
    let filesystem = fino::disk_filesystem(lua)?;
    // Emscripten's files have no hard links and cannot swap two directories.
    for name in ["copy_dir", "hard_link"] {
        filesystem.raw_remove(name)?;
    }
    unavailable(lua, "fs", &filesystem)?;
    ctx.raw_set("fs", filesystem)?;
    unavailable(lua, "process", &ctx.raw_get("process")?)?;
    for name in ["http", "tcp", "sqlite"] {
        let provider = lua.create_table()?;
        unavailable(lua, name, &provider)?;
        ctx.raw_set(name, provider)?;
    }
    ctx.raw_set("path", fino::native_paths(lua)?)?;
    let io = fino::standard_io(lua)?;
    install_input(lua, &io)?;
    ctx.raw_set("io", io)?;
    let names: Vec<String> = env.keys().cloned().collect();
    let environment = fino::environment(lua, move |name| env.get(name).map(Into::into))?;
    environment.raw_set(
        "names",
        lua.create_function(move |lua, ()| lua.create_sequence_from(names.clone()))?,
    )?;
    ctx.raw_set("env", environment)?;
    Ok(ctx)
}

/// Makes every function that `provider` lacks an error that names it.
fn unavailable(lua: &Lua, module: &'static str, provider: &Table) -> mlua::Result<()> {
    let missing = lua.create_function(move |_, (_, name): (Value, String)| -> mlua::Result<()> {
        Err(mlua::Error::runtime(format!(
            "{module}.{name} is not available in the playground. Install Fino to run this script."
        )))
    })?;
    provider.set_metatable(Some(lua.create_table_from([("__index", missing)])?))
}

fn install_print(lua: &Lua) -> mlua::Result<()> {
    let tostring: Function = lua.globals().get("tostring")?;
    let print = lua.create_function(move |_, values: MultiValue| {
        let mut line = Vec::new();
        for (index, value) in values.into_iter().enumerate() {
            if index > 0 {
                line.push(b'\t');
            }
            line.extend_from_slice(&tostring.call::<LuaString>(value)?.as_bytes());
        }
        line.push(b'\n');
        io::stdout().lock().write_all(&line)?;
        Ok(())
    })?;
    lua.globals().set("print", print)
}

/// `io.read` and `io.read_line` on the input that the page or the test gives.
fn install_input(lua: &Lua, io: &Table) -> mlua::Result<()> {
    io.raw_set(
        "read",
        lua.create_function(|lua, size: Value| {
            let size = match size {
                Value::Integer(size) if (1..=16_384).contains(&size) => size as usize,
                _ => {
                    return Err(mlua::Error::runtime(
                        "stdin read size must be an integer between 1 and 16384",
                    ));
                }
            };
            let mut bytes = vec![0; size];
            let count = io::stdin().lock().read(&mut bytes)?;
            (count > 0)
                .then(|| lua.create_string(&bytes[..count]))
                .transpose()
        })?,
    )?;
    io.raw_set(
        "read_line",
        lua.create_function(|lua, ()| {
            let mut line = Vec::new();
            if io::stdin().lock().read_until(b'\n', &mut line)? == 0 {
                return Ok(None);
            }
            if line.pop_if(|byte| *byte == b'\n').is_some() {
                line.pop_if(|byte| *byte == b'\r');
            }
            lua.create_string(line).map(Some)
        })?,
    )
}

/// JavaScript calls `fino_run`, so there is nothing to start.
fn main() {}
