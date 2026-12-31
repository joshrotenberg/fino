//! Fino's own stdout. A write that fails because the reader is gone, as in
//! `fino FILE | head`, raises an error of its own. If nothing catches it, the
//! command ends without a message.
use std::{
    error::Error,
    io::{self, ErrorKind, StdoutLock, Write},
};

use fino::{
    ClosedStdout, NoReader,
    mlua::{self, Lua, Table, Value},
};

/// What a shell reports for a program that SIGPIPE ended: 128 plus 13. Fino
/// ignores that signal and uses the status on every system.
pub(super) const CLOSED_STATUS: u8 = 141;

/// A writer for the process's stdout, which marks the error of a closed one.
pub(super) struct Output<W>(pub W);

impl<W> Output<W> {
    fn mark<T>(result: io::Result<T>) -> io::Result<T> {
        result.map_err(|error| match error.kind() {
            ErrorKind::BrokenPipe => {
                io::Error::new(ErrorKind::BrokenPipe, ClosedStdout::new(error.to_string()))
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
    mlua::Error::external(ClosedStdout::new("stdout is closed".to_owned()))
}

/// Whether an error that nothing caught says only that stdout is closed. It
/// does not when the clean-up of a scope failed after it.
pub(super) fn is_closed(error: &(dyn Error + 'static)) -> bool {
    if let Some(error) = error.downcast_ref::<mlua::Error>() {
        return match ClosedStdout::find(error) {
            Some(closed) => !closed.cleanup_failed(),
            None => error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| is_closed(error)),
        };
    }
    error.is::<NoReader>() || error.source().is_some_and(is_closed)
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
                            mlua::Error::external(ClosedStdout::new(text))
                        } else {
                            mlua::Error::runtime(text)
                        }
                    })
            })?,
        )?;
    }
    Ok(())
}
