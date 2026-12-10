use std::{
    fs::File,
    io::{self, Write},
};

use fino::mlua::{self, Lua, Table, Value};
use rustix::{io::fcntl_dupfd_cloexec, stdio::dup2_stdout};

/// Reserve the original stdout for a machine-readable stream. Any other
/// output, including inherited subprocess output, is sent to stderr.
pub(super) fn reserve_stdout() -> io::Result<File> {
    io::stdout().lock().flush()?;
    let output = File::from(fcntl_dupfd_cloexec(io::stdout(), 3)?);
    dup2_stdout(io::stderr())?;
    Ok(output)
}

struct PrintLine<F> {
    emit: F,
    bytes: Vec<u8>,
}

impl<F: Fn(&'static str, &[u8]) -> io::Result<()>> Write for PrintLine<F> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        (self.emit)("stdout", &self.bytes)?;
        self.bytes.clear();
        Ok(())
    }
}

pub(super) fn install_output(
    lua: &Lua,
    ctx: &Table,
    emit: impl Fn(&'static str, &[u8]) -> io::Result<()> + Clone + 'static,
) -> mlua::Result<()> {
    let print = emit.clone();
    super::cli_repl::install_print_to(lua, move || PrintLine {
        emit: print.clone(),
        bytes: Vec::new(),
    })?;
    let io: Table = ctx.raw_get("io")?;
    for (operation, stream, newline) in [
        ("write", "stdout", false),
        ("write-line", "stdout", true),
        ("write-error", "stderr", false),
        ("write-error-line", "stderr", true),
    ] {
        let emit = emit.clone();
        io.raw_set(
            operation,
            lua.create_function(move |_, value: Value| {
                let Value::String(value) = value else {
                    return Err(mlua::Error::runtime(format!(
                        "io.{operation} expects a string"
                    )));
                };
                if newline {
                    let mut bytes = value.as_bytes().to_vec();
                    bytes.push(b'\n');
                    emit(stream, &bytes)?;
                } else {
                    emit(stream, &value.as_bytes())?;
                }
                Ok(())
            })?,
        )?;
    }
    Ok(())
}
