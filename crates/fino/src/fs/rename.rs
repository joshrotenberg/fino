use std::{fs, io};

pub(super) fn move_file(source: &str, destination: &str, overwrite: bool) -> io::Result<()> {
    let kind = fs::symlink_metadata(source)?.file_type();
    if !(kind.is_file() || kind.is_symlink()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file or symlink at the source",
        ));
    }
    if source == destination {
        return Ok(());
    }
    if overwrite {
        fs::rename(source, destination)
    } else {
        rename_noreplace(source, destination)
    }
}

#[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
fn rename_noreplace(source: &str, destination: &str) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};

    renameat_with(CWD, source, CWD, destination, RenameFlags::NOREPLACE)?;
    Ok(())
}

#[cfg(windows)]
fn rename_noreplace(source: &str, destination: &str) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    let source: Vec<u16> = source.encode_utf16().chain([0]).collect();
    let destination: Vec<u16> = destination.encode_utf16().chain([0]).collect();
    // Paths are NUL-terminated, and both buffers outlive the call. Zero flags
    // requests a rename without replacement or a cross-volume copy.
    if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(any(
    target_vendor = "apple",
    target_os = "linux",
    target_os = "android",
    windows
)))]
fn rename_noreplace(_: &str, _: &str) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "exclusive rename is unavailable on this platform",
    ))
}
