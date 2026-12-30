//! Fino's own stdout. A write that fails because the reader is gone, as in
//! `fino FILE | head`, raises an error of its own. If nothing catches it, the
//! command ends without a message.
use std::{
    error::Error,
    fmt,
    io::{self, ErrorKind, StdoutLock, Write},
};

use fino::mlua::{self, Lua, Table, Value};

/// What a shell reports for a program that SIGPIPE ended: 128 plus 13. Fino
/// ignores that signal and uses the status on every system.
pub(super) const CLOSED_STATUS: u8 = 141;

/// The text of the failed write. A script that catches the error can show it.
#[derive(Debug)]
struct Closed(String);

impl fmt::Display for Closed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl Error for Closed {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&Gone)
    }
}

/// The source of every [`Closed`]. `serde_json` hides the error of its writer
/// and gives only what is below it.
#[derive(Debug)]
struct Gone;

impl fmt::Display for Gone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("stdout has no reader")
    }
}
impl Error for Gone {}

/// A writer for the process's stdout, which marks the error of a closed one.
pub(super) struct Output<W>(pub W);

impl<W> Output<W> {
    fn mark<T>(result: io::Result<T>) -> io::Result<T> {
        result.map_err(|error| match error.kind() {
            ErrorKind::BrokenPipe => {
                io::Error::new(ErrorKind::BrokenPipe, Closed(error.to_string()))
            }
            _ => error,
        })
    }
}

impl<W: Write> Write for Output<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Self::mark(self.0.write(bytes))
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        Self::mark(self.0.write_all(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        Self::mark(self.0.flush())
    }
}

pub(super) fn stdout() -> Output<StdoutLock<'static>> {
    Output(io::stdout().lock())
}

/// The error for a command that stops because its stdout is closed.
pub(super) fn closed() -> mlua::Error {
    mlua::Error::external(Closed("stdout is closed".to_owned()))
}

/// Whether an error that nothing caught comes from a closed stdout.
pub(super) fn is_closed(error: &(dyn Error + 'static)) -> bool {
    if let Some(error) = error.downcast_ref::<mlua::Error>() {
        return error.downcast_ref::<Closed>().is_some()
            || error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| is_closed(error));
    }
    error.is::<Gone>() || error.source().is_some_and(is_closed)
}

/// Replace the stdout functions of a `ctx.io` provider. Only the type of the
/// error differs from the ones `fino::standard_io` gives an embedding host.
pub(super) fn install(lua: &Lua, io: &Table) -> mlua::Result<()> {
    for (operation, ending) in [("write", &b""[..]), ("write_line", b"\n")] {
        io.raw_set(
            operation,
            lua.create_function(move |_, value: Value| {
                let Value::String(text) = value else {
                    return Err(mlua::Error::runtime(format!(
                        "io.{operation} expects a string"
                    )));
                };
                let mut output = stdout();
                output
                    .write_all(&text.as_bytes())
                    .and_then(|()| output.write_all(ending))
                    .and_then(|()| output.flush())
                    .map_err(|error| {
                        let text = format!("stdout: {error}");
                        if is_closed(&error) {
                            mlua::Error::external(Closed(text))
                        } else {
                            mlua::Error::runtime(text)
                        }
                    })
            })?,
        )?;
    }
    Ok(())
}
