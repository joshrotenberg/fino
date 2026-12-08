use std::io::{self, Write};

use mlua::{Error, Lua, Table, Value};

fn write_line(
    value: Value,
    operation: &str,
    stream: &str,
    mut output: impl Write,
) -> mlua::Result<()> {
    let Value::String(text) = value else {
        return Err(Error::runtime(format!("io.{operation} expects a string")));
    };
    output
        .write_all(&text.as_bytes())
        .and_then(|_| output.write_all(b"\n"))
        .and_then(|_| output.flush())
        .map_err(|error| Error::runtime(format!("{stream}: {error}")))
}

/// Create a `ctx.io` provider with checked `write-line(text)` on stdout.
pub fn standard_output(lua: &Lua) -> mlua::Result<Table> {
    let output = lua.create_table()?;
    output.raw_set(
        "write-line",
        lua.create_function(|_, value| {
            write_line(value, "write-line", "stdout", io::stdout().lock())
        })?,
    )?;
    Ok(output)
}

/// Create a `ctx.io` provider with checked line writers for stdout and stderr.
pub fn standard_io(lua: &Lua) -> mlua::Result<Table> {
    let output = standard_output(lua)?;
    output.raw_set(
        "write-error-line",
        lua.create_function(|_, value| {
            write_line(value, "write-error-line", "stderr", io::stderr().lock())
        })?,
    )?;
    Ok(output)
}
