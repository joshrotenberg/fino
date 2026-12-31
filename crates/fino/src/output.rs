use std::{
    error, fmt,
    io::{self, Write},
    sync::atomic::{AtomicBool, Ordering},
};

use mlua::{Error, Lua, Table, Value};

/// The error of the `fino` command for a write to its closed stdout. The
/// command reports nothing for it, unless a scope's clean-up failed as well.
#[derive(Debug)]
pub struct ClosedStdout {
    text: String,
    cleanup_failed: AtomicBool,
}

impl ClosedStdout {
    pub fn new(text: String) -> Self {
        Self {
            text,
            cleanup_failed: AtomicBool::new(false),
        }
    }

    /// Find it below contexts and tracebacks, alone or in an I/O error.
    pub fn find(error: &Error) -> Option<&Self> {
        error
            .downcast_ref()
            .or_else(|| error.downcast_ref::<io::Error>()?.get_ref()?.downcast_ref())
    }

    /// Whether a clean-up failed after this error, so the report says more
    /// than that stdout is closed.
    pub fn cleanup_failed(&self) -> bool {
        self.cleanup_failed.load(Ordering::Relaxed)
    }

    /// The flag is here because a wrapper around the error would change what
    /// a script reads and what a host finds with `downcast_ref`.
    pub(crate) fn note_failed_cleanup(error: &Error) {
        if let Some(closed) = Self::find(error) {
            closed.cleanup_failed.store(true, Ordering::Relaxed);
        }
    }
}

impl fmt::Display for ClosedStdout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}
impl error::Error for ClosedStdout {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        Some(&NoReader)
    }
}

/// The source of every [`ClosedStdout`]. `serde_json` hides the error of its
/// writer and gives only what is below it.
#[derive(Debug)]
pub struct NoReader;

impl fmt::Display for NoReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("stdout has no reader")
    }
}
impl error::Error for NoReader {}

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

/// Create a `ctx.io` provider with checked `write(text)` and `write_line(text)` on stdout.
pub fn standard_output(lua: &Lua) -> mlua::Result<Table> {
    let output = lua.create_table()?;
    output.raw_set(
        "write",
        lua.create_function(|_, value| {
            write_text(value, "write", "stdout", b"", io::stdout().lock())
        })?,
    )?;
    output.raw_set(
        "write_line",
        lua.create_function(|_, value| {
            write_text(value, "write_line", "stdout", b"\n", io::stdout().lock())
        })?,
    )?;
    Ok(output)
}

/// Create a `ctx.io` provider with byte and line writes on stdout and stderr.
pub fn standard_io(lua: &Lua) -> mlua::Result<Table> {
    let output = standard_output(lua)?;
    output.raw_set(
        "write_error",
        lua.create_function(|_, value| {
            write_text(value, "write_error", "stderr", b"", io::stderr().lock())
        })?,
    )?;
    output.raw_set(
        "write_error_line",
        lua.create_function(|_, value| {
            write_text(
                value,
                "write_error_line",
                "stderr",
                b"\n",
                io::stderr().lock(),
            )
        })?,
    )?;
    Ok(output)
}
