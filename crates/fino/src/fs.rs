use std::{fs, io};

use mlua::{BorrowedStr, Error, Lua, MaybeSend, Table, Value};

mod glob;
mod watch;

pub(crate) fn path_string(value: &Value, operation: &str) -> mlua::Result<BorrowedStr> {
    let Value::String(path) = value else {
        return Err(Error::runtime(format!("{operation} expects a string path")));
    };
    path.to_str()
        .map_err(|_| Error::runtime(format!("{operation} expects a UTF-8 path")))
}

fn path_error(operation: &str, path: &str, error: io::Error) -> Error {
    Error::runtime(format!("{operation} {path:?}: {error}"))
}

/// Create a filesystem provider exposing `read(path) -> string`. Place it
/// at `ctx.fs` to use the `@fino/fs` library. Paths are UTF-8 and the file's
/// bytes are passed through as a Luau string.
pub fn filesystem(
    lua: &Lua,
    read: impl Fn(&str) -> io::Result<Vec<u8>> + MaybeSend + 'static,
) -> mlua::Result<Table> {
    let fs = lua.create_table()?;
    fs.raw_set(
        "read",
        lua.create_function(move |lua, value: Value| {
            let path = path_string(&value, "fs.read")?;
            let contents = read(&path).map_err(|error| path_error("fs.read", &path, error))?;
            lua.create_string(contents)
        })?,
    )?;
    Ok(fs)
}

/// Create a disk-backed `ctx.fs` with `read`, `list`, `glob`, and `watch`.
/// Listing reports immediate entries. Globbing selects regular files.
pub fn disk_filesystem(lua: &Lua) -> mlua::Result<Table> {
    let provider = filesystem(lua, |path| fs::read(path))?;
    provider.raw_set(
        "list",
        lua.create_function(|lua, value: Value| {
            let path = path_string(&value, "fs.list")?;
            let failure = |error| path_error("fs.list", &path, error);
            let entries = lua.create_table()?;
            for (index, entry) in fs::read_dir(path.as_ref()).map_err(failure)?.enumerate() {
                let entry = entry.map_err(failure)?;
                let kind = entry.file_type().map_err(failure)?;
                let name = entry.file_name().into_string().map_err(|name| {
                    Error::runtime(format!(
                        "fs.list {:?}: entry {name:?} has a non-UTF-8 name",
                        path.as_ref()
                    ))
                })?;
                let kind = if kind.is_file() {
                    "file"
                } else if kind.is_dir() {
                    "directory"
                } else if kind.is_symlink() {
                    "symlink"
                } else {
                    "other"
                };
                entries.raw_set(
                    index + 1,
                    lua.create_table_from([("name", name.as_str()), ("kind", kind)])?,
                )?;
            }
            Ok(entries)
        })?,
    )?;
    provider.raw_set("glob", lua.create_function(glob::matching_files)?)?;
    provider.raw_set("watch", lua.create_function(watch::begin)?)?;
    Ok(provider)
}
