use std::io;

use mlua::{Error, Lua, MaybeSend, Table, Value};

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
        lua.create_function(move |lua, path: Value| {
            let Value::String(path) = path else {
                return Err(Error::runtime("fs.read expects a string path"));
            };
            let path = path
                .to_str()
                .map_err(|_| Error::runtime("fs.read expects a UTF-8 path"))?;
            let contents = read(&path)
                .map_err(|error| Error::runtime(format!("fs.read {:?}: {error}", path.as_ref())))?;
            lua.create_string(contents)
        })?,
    )?;
    Ok(fs)
}
