use std::{
    fs,
    io::{self, Write},
    path::{self, Path, PathBuf},
};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

pub(super) fn resolve_destination(path: &Path) -> io::Result<PathBuf> {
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
    Ok(parent.join(name))
}

fn destination(path: &str, overwrite: bool) -> io::Result<(PathBuf, Option<fs::Metadata>)> {
    let path = resolve_destination(Path::new(path))?;
    let existing = match fs::symlink_metadata(&path) {
        Ok(metadata) => Some(metadata),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    if let Some(metadata) = &existing {
        if !overwrite {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "destination already exists",
            ));
        }
        if !metadata.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a regular file at the destination",
            ));
        }
        if metadata.permissions().readonly() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "destination is read-only",
            ));
        }
    }
    Ok((path, existing))
}

pub(super) fn replace(path: &str, bytes: &[u8]) -> io::Result<()> {
    let (path, existing) = destination(path, true)?;
    #[cfg(not(unix))]
    let _ = existing;
    let mut builder = tempfile::Builder::new();
    builder.prefix(".fino-write-");
    #[cfg(unix)]
    if existing.is_none() {
        // Use ordinary new-file permissions, filtered by the host umask.
        builder.permissions(fs::Permissions::from_mode(0o666));
    }
    let mut staged = builder.tempfile_in(path.parent().unwrap_or(Path::new(".")))?;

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

pub(super) fn copy_file(source: &str, path: &str, overwrite: bool) -> io::Result<()> {
    let (path, _) = destination(path, overwrite)?;
    let (mut source, metadata) = open_copy_source(Path::new(source), true)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".fino-copy-")
        .tempfile_in(path.parent().unwrap_or(Path::new(".")))?;
    copy_regular_file(&mut source, staged.as_file_mut(), &metadata)?;
    drop(source);
    if overwrite {
        staged.persist(path)
    } else {
        staged.persist_noclobber(path)
    }
    .map_err(|error| error.error)?;
    Ok(())
}

pub(super) fn open_copy_source(
    path: &Path,
    follow_final_link: bool,
) -> io::Result<(fs::File, fs::Metadata)> {
    // Open without waiting for a pipe writer, then inspect the file that was opened.
    #[cfg(unix)]
    let source = {
        use rustix::fs::{Mode, OFlags, open};

        let mut flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
        if !follow_final_link {
            flags |= OFlags::NOFOLLOW;
        }
        fs::File::from(open(path, flags, Mode::empty())?)
    };
    #[cfg(windows)]
    let source = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

        let mut options = fs::OpenOptions::new();
        options.read(true);
        if !follow_final_link {
            options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        options.open(path)?
    };
    #[cfg(not(any(unix, windows)))]
    let source = {
        if !follow_final_link {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "opening a source without following a symlink is unavailable on this platform",
            ));
        }
        fs::File::open(path)?
    };
    let metadata = source.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file at the source",
        ));
    }
    Ok((source, metadata))
}

pub(super) fn copy_regular_file(
    source: &mut fs::File,
    destination: &mut fs::File,
    metadata: &fs::Metadata,
) -> io::Result<()> {
    io::copy(source, destination)?;
    #[cfg(unix)]
    destination.set_permissions(fs::Permissions::from_mode(
        metadata.permissions().mode() & 0o777,
    ))?;
    #[cfg(not(unix))]
    let _ = metadata;
    Ok(())
}
