//! The error of the HTTP provider and of the event-stream parser.
use std::fmt;

use mlua::Error;

/// A failure in the standard HTTP provider.
#[derive(Clone, Debug)]
pub struct HttpError {
    pub kind: &'static str,
    message: String,
}

impl HttpError {
    pub(crate) fn new(kind: &'static str, error: impl fmt::Display) -> Self {
        Self {
            kind,
            message: error.to_string(),
        }
    }

    pub(crate) fn lua(kind: &'static str, error: impl fmt::Display) -> Error {
        Error::external(Self::new(kind, error))
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "@fino/http: {}: {}", self.kind, self.message)
    }
}

impl std::error::Error for HttpError {}
