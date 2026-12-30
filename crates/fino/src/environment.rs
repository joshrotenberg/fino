use std::ffi::OsString;

use mlua::{Error, Lua, MaybeSend, Table, Value};

/// Create a read-only `ctx.env` provider with `get(name) -> string?`.
/// A missing value is nil. Present values use the platform's OS-string bytes.
/// A host can opt in to enumeration by attaching a names callback that
/// returns a dense sequence of names from the same environment.
pub fn environment(
    lua: &Lua,
    lookup: impl Fn(&str) -> Option<OsString> + MaybeSend + 'static,
) -> mlua::Result<Table> {
    let env = lua.create_table()?;
    env.raw_set(
        "get",
        lua.create_function(move |lua, value: Value| {
            let Value::String(name) = value else {
                return Err(Error::runtime("env.get expects a string name"));
            };
            let name = name
                .to_str()
                .map_err(|_| Error::runtime("env.get expects a UTF-8 name"))?;
            if name.is_empty() || name.contains(['=', '\0']) {
                return Err(Error::runtime(
                    "env.get expects a nonempty name without '=' or NUL",
                ));
            }
            lookup(&name)
                .map(|value| lua.create_string(value.as_encoded_bytes()))
                .transpose()
        })?,
    )?;
    Ok(env)
}
