use std::{
    fs::File,
    io::{self, Write},
};

use rustix::{io::fcntl_dupfd_cloexec, stdio::dup2_stdout};

/// Reserve the original stdout for a machine-readable stream. Any other
/// output, including inherited subprocess output, is sent to stderr.
pub(super) fn reserve_stdout() -> io::Result<File> {
    io::stdout().lock().flush()?;
    let output = File::from(fcntl_dupfd_cloexec(io::stdout(), 3)?);
    dup2_stdout(io::stderr())?;
    Ok(output)
}
