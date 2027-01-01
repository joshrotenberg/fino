//! The status and message of a script that ended itself with `process.exit`.
use std::fmt;

use mlua::{Error, Function, Lua, Value};

use crate::InterruptHandle;

/// The error an exit call raises. A host receives it from
/// [`InterruptHandle::run`](crate::InterruptHandle::run) and decides what to do.
/// Fino's library never ends the host's process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptExit {
    status: u8,
    message: Option<Vec<u8>>,
}

impl ScriptExit {
    pub(crate) fn new(status: u8, message: Option<Vec<u8>>) -> Self {
        Self { status, message }
    }

    /// Find the exit in an error returned by a call into the VM.
    pub fn from_error(error: &mlua::Error) -> Option<&Self> {
        error.downcast_ref()
    }

    pub fn status(&self) -> u8 {
        self.status
    }

    /// The bytes the script passed. The `fino` command writes them to stderr as one line.
    pub fn message(&self) -> Option<&[u8]> {
        self.message.as_deref()
    }
}

impl fmt::Display for ScriptExit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "script called process.exit with status {}", self.status)?;
        if let Some(message) = self.message() {
            write!(f, ": {}", String::from_utf8_lossy(message).trim_end())?;
        }
        Ok(())
    }
}
impl std::error::Error for ScriptExit {}

/// `ctx.process.exit`. It needs no operating system, so a context without
/// the process provider has it too.
pub(crate) fn function(lua: &Lua, interrupt: InterruptHandle) -> mlua::Result<Function> {
    lua.create_function(move |_, (status, message): (Value, Value)| {
        Err::<(), _>(interrupt.exit(requested(status, message)?))
    })
}

fn requested(status: Value, message: Value) -> mlua::Result<ScriptExit> {
    let invalid = |message: &str| Error::runtime(format!("ctx.process.exit: {message}"));
    let status = match status {
        Value::Integer(status) => u8::try_from(status).ok(),
        // Negative zero arrives as a float.
        Value::Number(0.0) => Some(0),
        _ => None,
    }
    .ok_or_else(|| invalid("status must be an integer between 0 and 255"))?;
    let message = match message {
        Value::Nil => None,
        Value::String(message) => Some(message.as_bytes().to_vec()),
        _ => return Err(invalid("message must be a string")),
    };
    Ok(ScriptExit::new(status, message))
}
