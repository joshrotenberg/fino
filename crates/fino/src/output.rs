use std::io::{self, Write};

use mlua::{Error, Lua, Table, Value};

fn write_text(
    value: Value,
    operation: &str,
    stream: &str,
    ending: &[u8],
    mut output: impl Write,
) -> mlua::Result<()> {
    let Value::String(text) = value else {
        return Err(Error::runtime(format!("io.{operation} expects a string")));
    };
    output
        .write_all(&text.as_bytes())
        .and_then(|_| output.write_all(ending))
        .and_then(|_| output.flush())
        .map_err(|error| Error::runtime(format!("{stream}: {error}")))
}

/// Create a `ctx.io` provider with checked `write(text)` and `write-line(text)` on stdout.
pub fn standard_output(lua: &Lua) -> mlua::Result<Table> {
    let output = lua.create_table()?;
    output.raw_set(
        "write",
        lua.create_function(|_, value| {
            write_text(value, "write", "stdout", b"", io::stdout().lock())
        })?,
    )?;
    output.raw_set(
        "write-line",
        lua.create_function(|_, value| {
            write_text(value, "write-line", "stdout", b"\n", io::stdout().lock())
        })?,
    )?;
    Ok(output)
}

/// Create a `ctx.io` provider with byte and line writes on stdout and stderr.
pub fn standard_io(lua: &Lua) -> mlua::Result<Table> {
    let output = standard_output(lua)?;
    output.raw_set(
        "write-error",
        lua.create_function(|_, value| {
            write_text(value, "write-error", "stderr", b"", io::stderr().lock())
        })?,
    )?;
    output.raw_set(
        "write-error-line",
        lua.create_function(|_, value| {
            write_text(
                value,
                "write-error-line",
                "stderr",
                b"\n",
                io::stderr().lock(),
            )
        })?,
    )?;
    Ok(output)
}
