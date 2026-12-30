use std::{fs, io, path::Path};

/// Copies the built `fino` runner to `destination`, ready to execute at once.
///
/// Copying inside the test process would hold a writable descriptor on the copy while other test
/// threads start children. A child forked in that window keeps the descriptor until its own exec,
/// and the kernel refuses to execute the copy with `ETXTBSY` for as long as it does. A short-lived
/// `cp` owns the only writable descriptor instead, and has closed it by the time it exits.
pub(crate) fn copy_runner(destination: &Path) -> io::Result<()> {
    let source = Path::new(env!("CARGO_BIN_EXE_fino"));
    #[cfg(unix)]
    {
        let copy = std::process::Command::new("cp")
            .arg("--")
            .args([source, destination])
            .output()?;
        if !copy.status.success() {
            return Err(io::Error::other(format!(
                "cp {} {}: {}: {}",
                source.display(),
                destination.display(),
                copy.status,
                String::from_utf8_lossy(&copy.stderr).trim_end()
            )));
        }
        // `cp` applies the umask to a new file. Match `fs::copy`, which carries the source mode over.
        fs::set_permissions(destination, fs::metadata(source)?.permissions())
    }
    #[cfg(not(unix))]
    fs::copy(source, destination).map(drop)
}
