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

/// Gives the staged file its name, unless that name exists.
fn publish_new(staged: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    #[cfg(not(target_os = "emscripten"))]
    staged
        .persist_noclobber(path)
        .map_err(|error| error.error)?;
    #[cfg(target_os = "emscripten")]
    {
        let staged = staged.into_temp_path();
        super::rename::rename_noreplace(&staged, path)?;
        staged.keep()?;
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "emscripten"))]
pub(super) fn create_new(path: &str, bytes: &[u8], mode: u32) -> io::Result<()> {
    let (path, _) = destination(path, false)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".fino-write-new-")
        .permissions(fs::Permissions::from_mode(mode))
        .tempfile_in(path.parent().unwrap_or(Path::new(".")))?;
    verify_creation_mode(staged.as_file(), mode)?;
    #[cfg(target_os = "macos")]
    verify_no_extended_acl(staged.as_file())?;
    staged.write_all(bytes)?;
    publish_new(staged, &path)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "emscripten")))]
pub(super) fn create_new(_: &str, _: &[u8], _: u32) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "explicit file creation modes are supported on Linux and macOS",
    ))
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "emscripten"))]
fn verify_creation_mode(file: &fs::File, requested: u32) -> io::Result<()> {
    let actual = file.metadata()?.permissions().mode() & 0o7777;
    if actual & !requested != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("staging file mode {actual:04o} exceeds requested mode {requested:04o}"),
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn verify_no_extended_acl(file: &fs::File) -> io::Result<()> {
    use std::ffi::{c_int, c_void};
    use std::os::fd::AsRawFd;

    const ACL_TYPE_EXTENDED: c_int = 0x100;
    const ACL_FIRST_ENTRY: c_int = 0;

    unsafe extern "C" {
        fn acl_get_fd_np(fd: c_int, acl_type: c_int) -> *mut c_void;
        fn acl_valid(acl: *mut c_void) -> c_int;
        fn acl_get_entry(acl: *mut c_void, entry_id: c_int, entry: *mut *mut c_void) -> c_int;
        fn acl_free(acl: *mut c_void) -> c_int;
    }

    // SAFETY: The file keeps its descriptor open for the whole call.
    let acl = unsafe { acl_get_fd_np(file.as_raw_fd(), ACL_TYPE_EXTENDED) };
    if acl.is_null() {
        let error = io::Error::last_os_error();
        // Darwin reports ENOENT when the open file has no ACL.
        return if error.kind() == io::ErrorKind::NotFound {
            Ok(())
        } else {
            Err(error)
        };
    }

    let mut entry = std::ptr::null_mut();
    // SAFETY: The non-null ACL came from acl_get_fd_np. The output pointer
    // stays valid for the call, and the borrowed entry never outlives the ACL.
    let result = unsafe {
        if acl_valid(acl) != 0 {
            Err(io::Error::last_os_error())
        } else if acl_get_entry(acl, ACL_FIRST_ENTRY, &mut entry) == 0 {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "staging file has an extended ACL",
            ))
        } else {
            let error = io::Error::last_os_error();
            // Darwin returns EINVAL for the first entry of a valid empty ACL.
            if error.raw_os_error() == Some(rustix::io::Errno::INVAL.raw_os_error()) {
                Ok(())
            } else {
                Err(error)
            }
        }
    };
    // SAFETY: This releases the allocation from acl_get_fd_np exactly once.
    unsafe { acl_free(acl) };
    result
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[test]
fn creation_mode_check_rejects_extra_permissions_on_an_empty_descriptor() -> io::Result<()> {
    let file = tempfile::tempfile()?;
    file.set_permissions(fs::Permissions::from_mode(0o640))?;
    assert_eq!(file.metadata()?.len(), 0);
    assert_eq!(
        verify_creation_mode(&file, 0o600).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    verify_creation_mode(&file, 0o660)?;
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
        staged.persist(path).map_err(|error| error.error)?;
        Ok(())
    } else {
        publish_new(staged, &path)
    }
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
