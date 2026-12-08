use std::io::{self, Write};

use mlua::{Error, Lua, Table, Value};

/// Create a `ctx.io` provider with `write-line(text)`. It writes the bytes
/// and a newline to stdout and reports write or flush errors to the script.
pub fn standard_output(lua: &Lua) -> mlua::Result<Table> {
    let output = lua.create_table()?;
    output.raw_set(
        "write-line",
        lua.create_function(|_, value: Value| {
            let Value::String(text) = value else {
                return Err(Error::runtime("io.write-line expects a string"));
            };
            let mut stdout = io::stdout().lock();
            stdout
                .write_all(&text.as_bytes())
                .and_then(|_| stdout.write_all(b"\n"))
                .and_then(|_| stdout.flush())
                .map_err(|error| Error::runtime(format!("stdout: {error}")))
        })?,
    )?;
    Ok(output)
}
