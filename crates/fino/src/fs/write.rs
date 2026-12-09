use std::{
    fs,
    io::{self, Write},
    path::{self, Path},
};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

pub(super) fn replace(path: &str, bytes: &[u8]) -> io::Result<()> {
    let path = Path::new(path);
    // Path::file_name normalizes trailing separators and "/.". Preserve
    // their directory-only semantics when resolving the parent first.
    let leaf = path
        .as_os_str()
        .as_encoded_bytes()
        .rsplit(|&byte| path::is_separator(char::from(byte)))
        .next()
        .unwrap_or_default();
    let name = path
        .file_name()
        .filter(|_| !matches!(leaf, b"" | b"." | b".."))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "expected a file path"))?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    #[cfg(not(windows))]
    let parent = parent.canonicalize()?;
    // Keep the ordinary Win32 path spelling when looking up the final name.
    #[cfg(windows)]
    let parent = path::absolute(parent)?;
    let path = parent.join(name);
    let existing = match fs::symlink_metadata(&path) {
        Ok(metadata) => Some(metadata),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    if existing
        .as_ref()
        .is_some_and(|metadata| !metadata.is_file())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file at the destination",
        ));
    }
    if existing
        .as_ref()
        .is_some_and(|metadata| metadata.permissions().readonly())
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "destination is read-only",
        ));
    }
    let mut builder = tempfile::Builder::new();
    builder.prefix(".fino-write-");
    #[cfg(unix)]
    if existing.is_none() {
        // Use ordinary new-file permissions, filtered by the host umask.
        builder.permissions(fs::Permissions::from_mode(0o666));
    }
    let mut staged = builder.tempfile_in(parent)?;

    staged.write_all(bytes)?;
    #[cfg(unix)]
    if let Some(metadata) = existing {
        let mode = metadata.permissions().mode() & 0o777;
        staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(mode))?;
    }
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
}
