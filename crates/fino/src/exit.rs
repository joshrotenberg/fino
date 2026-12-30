//! The status and message of a script that ended itself with `process.exit`.
use std::fmt;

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
