//! One explicit native directory-creation primitive, usable without a terminal.
use std::io;

use mlua::{Lua, MultiValue, Table, Value};

use crate::InterruptHandle;

fn invalid(message: &str) -> mlua::Error {
    mlua::Error::runtime(format!("fino.fs.mkdir: {message}"))
}

fn request(args: MultiValue) -> mlua::Result<(String, bool)> {
    if args.is_empty() || args.len() > 2 {
        return Err(invalid("expected path and optional options table"));
    }
    let Value::String(path) = &args[0] else {
        return Err(invalid("path must be a string"));
    };
    let path = path
        .to_str()
        .map_err(|_| invalid("path must be UTF-8"))?
        .to_owned();
    if path.is_empty() || path.contains('\0') {
        return Err(invalid("path must be nonempty without NUL"));
    }
    let mut parents = false;
    match args.get(1) {
        None | Some(Value::Nil) => {}
        Some(Value::Table(options)) => {
            for entry in options.pairs::<Value, Value>() {
                let (key, value) = entry?;
                if !matches!(key, Value::String(key) if key.as_bytes().as_ref() == b"parents") {
                    return Err(invalid("unknown option; expected parents"));
                }
                let Value::Boolean(value) = value else {
                    return Err(invalid("parents must be a boolean"));
                };
                parents = value;
            }
        }
        _ => return Err(invalid("options must be a table")),
    }
    Ok((path, parents))
}

fn failure(lua: &Lua, path: String, error: io::Error) -> mlua::Result<Table> {
    let kind = match error.kind() {
        io::ErrorKind::AlreadyExists => "already-exists",
        io::ErrorKind::NotFound => "not-found",
        io::ErrorKind::PermissionDenied => "permission-denied",
        io::ErrorKind::NotADirectory => "not-directory",
        _ => "io",
    };
    let table = lua.create_table()?;
    table.raw_set("operation", "mkdir")?;
    table.raw_set("path", path)?;
    table.raw_set("kind", kind)?;
    table.raw_set("message", error.to_string())?;
    table.raw_set("os-code", error.raw_os_error())?;
    Ok(table)
}

pub(crate) fn install(lua: &Lua, interrupt: InterruptHandle) -> mlua::Result<()> {
    let module = lua.create_table()?;
    module.raw_set(
        "mkdir",
        lua.create_function(move |lua, args: MultiValue| {
            let (path, parents) = request(args)?;
            let _operation = interrupt.enter();
            interrupt.check()?;
            let result = if parents {
                std::fs::create_dir_all(&path)
            } else {
                std::fs::create_dir(&path)
            };
            interrupt.check()?;
            match result {
                Ok(()) => Ok((Some(true), None)),
                Err(error) => Ok((None, Some(failure(lua, path, error)?))),
            }
        })?,
    )?;
    lua.register_module("fino.fs", module)?;
    lua.load("local fs=require('fino.fs'); repl.doc(fs.mkdir, {args={'path', 'options?'}, doc='Create a directory explicitly. Returns true, nil or nil, failure with operation/path/kind/message/os-code. Nonempty UTF-8 path without NUL; caller cwd. Options: parents (boolean, default false). With parents=true, create ancestors and accept an existing directory. Native symlink/umask rules; earlier effects remain on failure. No shell expansion or implicit compiler preparation.'})").exec()
}
