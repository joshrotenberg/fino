mod cli_input;
mod cli_repl;
mod image;

use std::{
    env,
    error::Error,
    ffi::{OsStr, OsString},
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use fino::{
    Entry, InterruptHandle, Interrupted,
    mlua::{self, Function, Lua, Table, Value},
};

const USAGE: &str = "\
Usage: fino [-i] FILE [ARG ...]
       fino [-i] task FILE NAME [ARG ...]
       fino check FILE
       fino emit FILE
       fino build [--bytecode] FILE -o APP";

const BUILD_USAGE: &str = "Usage: fino build [--bytecode] FILE -o APP";

fn main() -> ExitCode {
    match dispatch(env::args_os().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = writeln!(io::stderr().lock(), "{e}");
            if e.downcast_ref::<mlua::Error>()
                .and_then(mlua::Error::downcast_ref::<Interrupted>)
                .is_some()
            {
                ExitCode::from(130)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

fn dispatch(args: Vec<OsString>) -> Result<(), Box<dyn Error>> {
    if let Some(payload) = image::payload()? {
        let (interactive, argv) = match args.split_first() {
            Some((flag, rest)) if flag == "-i" => (true, rest),
            _ => (false, args.as_slice()),
        };
        return run(Program::Standalone(payload), argv, interactive);
    }

    let Some((first, rest)) = args.split_first() else {
        return Err(USAGE.into());
    };
    match first.to_str() {
        Some("--help" | "-h") if rest.is_empty() => writeln!(io::stdout().lock(), "{USAGE}")?,
        Some("--version" | "-V") if rest.is_empty() => {
            writeln!(io::stdout().lock(), "fino {}", env!("CARGO_PKG_VERSION"))?
        }
        Some("check" | "emit") => {
            let [file] = rest else {
                return Err(USAGE.into());
            };
            let path = Path::new(file);
            if first == "check" {
                fino::check_file(path)?;
            } else {
                io::stdout()
                    .lock()
                    .write_all(fino::emit_file(path)?.as_bytes())?;
            }
        }
        Some("build") => build(rest)?,
        Some("-i") => {
            let (entry, args) = rest.split_first().ok_or(USAGE)?;
            run_file(entry, args, true)?;
        }
        _ => run_file(first, rest, false)?,
    }
    Ok(())
}

fn build(args: &[OsString]) -> Result<(), Box<dyn Error>> {
    if let [flag] = args
        && (flag == "--help" || flag == "-h")
    {
        writeln!(io::stdout().lock(), "{BUILD_USAGE}")?;
        return Ok(());
    }
    let (bytecode, args) = match args.split_first() {
        Some((flag, rest)) if flag == "--bytecode" => (true, rest),
        _ => (false, args),
    };
    let [entry, flag, output] = args else {
        return Err(BUILD_USAGE.into());
    };
    if flag != "-o" {
        return Err(BUILD_USAGE.into());
    }
    let bundle = fino::bundle::build(Path::new(entry), bytecode)?;
    image::write(Path::new(output), &bundle.payload, &bundle.inputs)
}

enum Program<'a> {
    File(&'a Path, Option<&'a OsStr>),
    Standalone(&'static [u8]),
}

fn run_file(entry: &OsStr, rest: &[OsString], interactive: bool) -> Result<(), Box<dyn Error>> {
    let (path, task, args) = if entry == "task" {
        let [file, task, argv @ ..] = rest else {
            return Err(USAGE.into());
        };
        (Path::new(file), Some(task.as_os_str()), argv)
    } else {
        (Path::new(entry), None, rest)
    };
    run(Program::File(path, task), args, interactive)
}

fn run(program: Program<'_>, args: &[OsString], interactive: bool) -> Result<(), Box<dyn Error>> {
    let lua = Lua::new();
    run_in_vm(&lua, program, args, interactive).map_err(|error| {
        match error.downcast::<mlua::Error>() {
            Ok(error) => Box::new(fino::remap_runtime_error(&lua, *error)),
            Err(error) => error,
        }
    })
}

fn run_in_vm(
    lua: &Lua,
    program: Program<'_>,
    args: &[OsString],
    interactive: bool,
) -> Result<(), Box<dyn Error>> {
    lua.set_compiler(mlua::chunk::Compiler::new().set_type_info_level(1));
    if interactive {
        cli_repl::install_print(lua)?;
    }
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(lua);
    #[cfg(unix)]
    {
        let handle = interrupt.clone();
        // SAFETY: the handler only touches lock-free atomics or exits the process.
        unsafe {
            signal_hook::low_level::register(signal_hook::consts::SIGINT, move || {
                if !handle.request() {
                    signal_hook::low_level::exit(130);
                }
            })
        }?;
    }
    let (path, task, entry, packaged_env) = match program {
        Program::File(path, task) => {
            let entry = interrupt.run(|| fino::load_entry(lua, path))?;
            (path.to_owned(), task, entry, None)
        }
        Program::Standalone(payload) => {
            // SAFETY: this resource comes from the running native image. The
            // builder pairs bytecode with the very runner that compiled it.
            let app = interrupt.run(|| unsafe { fino::bundle::load_entry(lua, payload) })?;
            (
                PathBuf::from(app.entry_name),
                None,
                app.entry,
                Some(app.environment),
            )
        }
    };
    let (function, exports) = entry_function(lua, &path, entry, task)?;
    let argv = lua.create_table_with_capacity(args.len(), 0)?;
    for (index, arg) in args.iter().enumerate() {
        argv.raw_set(index + 1, lua.create_string(arg.as_encoded_bytes())?)?;
    }

    let ctx = fino::standard_context(lua, interrupt.clone())?;
    ctx.raw_set("fs", fino::disk_filesystem(lua)?)?;
    ctx.raw_set("path", fino::native_paths(lua)?)?;
    let input = cli_input::Input::new(interrupt.clone());
    let io = fino::standard_io(lua)?;
    input.install(lua, &io)?;
    ctx.raw_set("io", io)?;
    ctx.raw_set(
        "env",
        fino::environment(lua, |name| std::env::var_os(name))?,
    )?;
    if interactive {
        let workspace = interrupt.run(|| function.call::<Value>((&ctx, &argv)))?;
        let exports = exports.map_or_else(|| lua.create_table(), Ok)?;
        let mut repl = match packaged_env {
            Some(env) => fino::Repl::in_environment(lua, env, exports, workspace, ctx, argv)?,
            None => fino::Repl::new(lua, &path, exports, workspace, ctx, argv)?,
        };
        cli_repl::run(&mut repl, &input, &interrupt)?;
    } else {
        interrupt.run(|| function.call::<()>((ctx, argv)))?;
    }
    Ok(())
}

fn entry_function(
    lua: &Lua,
    path: &Path,
    entry: Entry,
    task: Option<&OsStr>,
) -> mlua::Result<(Function, Option<Table>)> {
    match entry {
        Entry::Script(chunk) => {
            if task.is_some() {
                return Err(mlua::Error::runtime(format!(
                    "{}: top-level Luau scripts do not export named tasks",
                    path.display()
                )));
            }
            Ok((chunk, None))
        }
        Entry::Module(exports) => {
            let (table, name) = match task {
                Some(name) => (exports.raw_get::<Table>("tasks")?, name),
                None => (exports.clone(), OsStr::new("main")),
            };
            let key = lua.create_string(name.as_encoded_bytes())?;
            let function = table.raw_get::<Option<Function>>(key)?.ok_or_else(|| {
                mlua::Error::runtime(format!("{}: missing function {:?}", path.display(), name))
            })?;
            Ok((function, Some(exports)))
        }
    }
}
