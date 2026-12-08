use std::path::Path;

use mlua::{Lua, Table, Value};

use crate::fs::path_string;

/// Create a `ctx.path` provider that joins UTF-8 paths using this OS's rules.
pub fn native_paths(lua: &Lua) -> mlua::Result<Table> {
    let paths = lua.create_table()?;
    paths.raw_set(
        "join",
        lua.create_function(|lua, (base, child): (Value, Value)| {
            let base = path_string(&base, "path.join")?;
            let child = path_string(&child, "path.join")?;
            let joined = Path::new(base.as_ref()).join(child.as_ref());
            lua.create_string(joined.as_os_str().as_encoded_bytes())
        })?,
    )?;
    Ok(paths)
}
