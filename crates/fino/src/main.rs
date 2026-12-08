use std::{
    env,
    error::Error,
    ffi::{OsStr, OsString},
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

use fino::{
    InterruptHandle, Interrupted,
    mlua::{self, Function, Lua, Table},
};

const USAGE: &str = "\
Usage: fino FILE [ARG ...]
       fino task FILE NAME [ARG ...]
       fino check FILE
       fino emit FILE";

fn main() -> ExitCode {
    match dispatch(env::args_os().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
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
        Some("task") => {
            let [file, task, argv @ ..] = rest else {
                return Err(USAGE.into());
            };
            run(Path::new(file), Some(task), argv)?;
        }
        _ => run(Path::new(first), None, rest)?,
    }
    Ok(())
}

fn run(path: &Path, task: Option<&OsStr>, args: &[OsString]) -> mlua::Result<()> {
    let lua = Lua::new();
    lua.set_compiler(mlua::chunk::Compiler::new().set_type_info_level(1));
    let exports = fino::load_module(&lua, path)?;
    let (table, name) = match task {
        Some(name) => (exports.raw_get::<Table>("tasks")?, name),
        None => (exports, OsStr::new("main")),
    };
    let key = lua.create_string(name.as_encoded_bytes())?;
    let function = table.raw_get::<Option<Function>>(key)?.ok_or_else(|| {
        mlua::Error::runtime(format!("{}: missing function {:?}", path.display(), name))
    })?;
    let argv = lua.create_table_with_capacity(args.len(), 0)?;
    for (index, arg) in args.iter().enumerate() {
        argv.raw_set(index + 1, lua.create_string(arg.as_encoded_bytes())?)?;
    }

    let interrupt = InterruptHandle::default();
    let ctx = fino::standard_context(&lua, interrupt.clone())?;
    interrupt.install_vm_hook(&lua);
    interrupt.run(|| {
        #[cfg(unix)]
        {
            let handle = interrupt.clone();
            // SAFETY: request only touches lock-free atomics. The process
            // owns the handler until exit, including final diagnostic output.
            unsafe {
                signal_hook::low_level::register(signal_hook::consts::SIGINT, move || {
                    if !handle.request() {
                        signal_hook::low_level::exit(130);
                    }
                })
            }?;
        }
        function.call::<()>((ctx, argv))
    })
}
