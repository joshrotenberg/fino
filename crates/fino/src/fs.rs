use std::{fs, io, time::UNIX_EPOCH};

use mlua::{BorrowedStr, Error, Lua, MaybeSend, Table, Value};

mod glob;
mod temporary;
mod watch;
mod write;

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

fn mkdir(_: &Lua, (path, options): (Value, Value)) -> mlua::Result<()> {
    let path = path_string(&path, "fs.mkdir")?;
    if path.is_empty() {
        return Err(Error::runtime("fs.mkdir expects a non-empty path"));
    }
    let parents = match options {
        Value::Nil => false,
        Value::Table(options) => match options.raw_get::<Value>("parents")? {
            Value::Nil => false,
            Value::Boolean(parents) => parents,
            _ => return Err(Error::runtime("fs.mkdir expects a boolean parents option")),
        },
        _ => return Err(Error::runtime("fs.mkdir expects an options table")),
    };
    crate::InterruptHandle::check_active()?;
    let result = if parents {
        fs::create_dir_all(path.as_ref())
    } else {
        fs::create_dir(path.as_ref())
    };
    result.map_err(|error| path_error("fs.mkdir", &path, error))
}

fn kind(file_type: fs::FileType) -> &'static str {
    if file_type.is_file() {
        "file"
    } else if file_type.is_dir() {
        "directory"
    } else if file_type.is_symlink() {
        "symlink"
    } else {
        "other"
    }
}

fn metadata(lua: &Lua, path: &str) -> mlua::Result<Option<Table>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(path_error("fs.metadata", path, error)),
    };
    let result = lua.create_table()?;
    result.raw_set("kind", kind(metadata.file_type()))?;
    result.raw_set("size", metadata.is_file().then_some(metadata.len()))?;
    result.raw_set("readonly", metadata.permissions().readonly())?;
    let modified = metadata.modified().ok().map(|time| {
        time.duration_since(UNIX_EPOCH).map_or_else(
            |before| -before.duration().as_secs_f64(),
            |after| after.as_secs_f64(),
        )
    });
    result.raw_set("modified", modified)?;
    Ok(Some(result))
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

/// Create a disk-backed `ctx.fs` with byte reads and writes, metadata,
/// directory creation and listing, globbing, and scope-owned temporary paths and watches.
pub fn disk_filesystem(lua: &Lua) -> mlua::Result<Table> {
    let provider = filesystem(lua, |path| fs::read(path))?;
    provider.raw_set(
        "write",
        lua.create_function(|_, (path, contents): (Value, Value)| {
            let path = path_string(&path, "fs.write")?;
            let Value::String(contents) = contents else {
                return Err(Error::runtime("fs.write expects a byte string"));
            };
            write::replace(&path, &contents.as_bytes())
                .map_err(|error| path_error("fs.write", &path, error))
        })?,
    )?;
    provider.raw_set("mkdir", lua.create_function(mkdir)?)?;
    provider.raw_set(
        "metadata",
        lua.create_function(|lua, value: Value| {
            let path = path_string(&value, "fs.metadata")?;
            metadata(lua, &path)
        })?,
    )?;
    provider.raw_set(
        "list",
        lua.create_function(|lua, value: Value| {
            let path = path_string(&value, "fs.list")?;
            let failure = |error| path_error("fs.list", &path, error);
            let entries = lua.create_table()?;
            for (index, entry) in fs::read_dir(path.as_ref()).map_err(failure)?.enumerate() {
                crate::InterruptHandle::check_active()?;
                let entry = entry.map_err(failure)?;
                let file_type = entry.file_type().map_err(failure)?;
                let name = entry.file_name().into_string().map_err(|name| {
                    Error::runtime(format!(
                        "fs.list {:?}: entry {name:?} has a non-UTF-8 name",
                        path.as_ref()
                    ))
                })?;
                entries.raw_set(
                    index + 1,
                    lua.create_table_from([("name", name.as_str()), ("kind", kind(file_type))])?,
                )?;
            }
            Ok(entries)
        })?,
    )?;
    provider.raw_set("glob", lua.create_function(glob::matching_files)?)?;
    provider.raw_set("temp_dir", lua.create_function(temporary::dir)?)?;
    provider.raw_set("temp_file", lua.create_function(temporary::file)?)?;
    provider.raw_set("watch", lua.create_function(watch::begin)?)?;
    Ok(provider)
}
