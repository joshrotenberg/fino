use std::{fs, io, path::Path};

use super::{symlink, write};

mod source;

pub(super) fn move_file(source: &str, destination: &str, overwrite: bool) -> io::Result<()> {
    let (source, destination) = (Path::new(source), Path::new(destination));
    let original = fs::symlink_metadata(source)?;
    let kind = original.file_type();
    if !(kind.is_file() || kind.is_symlink()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file or symlink at the source",
        ));
    }
    if source.as_os_str() == destination.as_os_str() {
        return Ok(());
    }
    match rename_entry(source, destination, overwrite) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            move_across_filesystems(source, destination, overwrite, original)
        }
        result => result,
    }
}

fn move_across_filesystems(
    source_path: &Path,
    destination: &Path,
    overwrite: bool,
    original: fs::Metadata,
) -> io::Result<()> {
    let original = source::Snapshot::at_start(source_path, original)?;
    let destination = write::resolve_destination(destination)?;
    if !overwrite {
        match fs::symlink_metadata(&destination) {
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "destination already exists",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    let parent = destination.parent().unwrap_or(Path::new("."));
    #[cfg(unix)]
    let parent_directory = fs::File::open(parent)?;
    let staging = tempfile::Builder::new()
        .prefix(".fino-move-")
        .tempdir_in(parent)?;
    let staged = staging.path().join("entry");
    let kind = original.kind();
    if kind.is_symlink() {
        symlink::duplicate(source_path, &staged, kind)?;
    } else {
        let (mut source_file, metadata) = write::open_copy_source(source_path, false)?;
        original.verify_open_file(&source_file, &metadata)?;
        let mut staged_file = fs::File::create_new(&staged)?;
        write::copy_regular_file(&mut source_file, &mut staged_file, &metadata)?;
        staged_file.sync_all()?;
    }
    original.verify_path(source_path)?;
    rename_entry(&staged, &destination, overwrite)?;
    #[cfg(unix)]
    parent_directory.sync_all().map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("destination published, but syncing its parent failed: {error}"),
        )
    })?;

    original
        .verify_path(source_path)
        .and_then(|()| source::remove_entry(source_path, kind))
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("destination published, but source removal failed: {error}"),
            )
        })
}

fn rename_entry(source: &Path, destination: &Path, overwrite: bool) -> io::Result<()> {
    if overwrite {
        fs::rename(source, destination)
    } else {
        rename_noreplace(source, destination)
    }
}

#[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
pub(super) fn rename_noreplace(source: &Path, destination: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};

    renameat_with(CWD, source, CWD, destination, RenameFlags::NOREPLACE)?;
    Ok(())
}

/// Emscripten has neither `renameat2` nor hard links. Its files belong to one
/// thread, so nothing can create the destination after the look.
#[cfg(target_os = "emscripten")]
pub(super) fn rename_noreplace(source: &Path, destination: &Path) -> io::Result<()> {
    match fs::symlink_metadata(destination) {
        Ok(_) => Err(rustix::io::Errno::EXIST.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::rename(source, destination),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn rename_noreplace(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    let source: Vec<u16> = source.as_os_str().encode_wide().chain([0]).collect();
    let destination: Vec<u16> = destination.as_os_str().encode_wide().chain([0]).collect();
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
    target_os = "emscripten",
    windows
)))]
fn rename_noreplace(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "exclusive rename is unavailable on this platform",
    ))
}
