use std::{
    ffi::OsStr,
    fs, io,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Path, PathBuf},
};

use mlua::Error;
use rustix::fs::{self as fd, AtFlags, CWD, Dir, FileType, Mode, OFlags, Stat};

use crate::InterruptHandle;
use crate::fs::{rename, write};

const OPEN_DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);
const OPEN_FILE: OFlags = OFlags::RDONLY
    .union(OFlags::NONBLOCK)
    .union(OFlags::NOCTTY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

struct Directory {
    source: Dir,
    stat: Stat,
    output: PathBuf,
}

pub(in crate::fs) fn copy_dir(source: &Path, destination: &Path) -> mlua::Result<()> {
    let failure = |error: io::Error| {
        Error::runtime(format!(
            "fs.copy_dir {source:?} to {destination:?}: {error}"
        ))
    };
    let fd_failure = |error: rustix::io::Errno| failure(error.into());
    InterruptHandle::check_active()?;
    let (source_dir, destination) = prepare(source, destination).map_err(failure)?;
    let parent = destination
        .parent()
        .expect("resolved destination has a parent");
    let staging = tempfile::Builder::new()
        .prefix(".fino-copy-dir-")
        .tempdir_in(parent)
        .map_err(failure)?;
    let staged = staging.path().to_path_buf();
    let staging_stat = fd::stat(&staged).map_err(fd_failure)?;
    let stat = fd::fstat(source_dir.fd().map_err(fd_failure)?).map_err(fd_failure)?;

    let mut stack = vec![Directory {
        source: source_dir,
        stat,
        output: staged.clone(),
    }];
    let mut directory_modes = Vec::new();
    while let Some(directory) = stack.last_mut() {
        InterruptHandle::check_active()?;
        let Some(entry) = directory.source.next() else {
            let finished = stack.pop().expect("visited directory");
            let mode = Mode::from_raw_mode(finished.stat.st_mode).bits() & 0o777;
            #[allow(clippy::useless_conversion, reason = "mode_t differs by platform")]
            directory_modes.push((finished.output, u32::from(mode)));
            continue;
        };
        let entry = entry.map_err(fd_failure)?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let output = directory.output.join(OsStr::from_bytes(name.to_bytes()));
        let source_fd = directory.source.fd().map_err(fd_failure)?;
        let stat = fd::statat(source_fd, name, AtFlags::SYMLINK_NOFOLLOW).map_err(fd_failure)?;
        match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => {
                let child = fd::openat(source_fd, name, OPEN_DIRECTORY, Mode::empty())
                    .map_err(fd_failure)?;
                let stat = fd::fstat(&child).map_err(fd_failure)?;
                if same_dir(&stat, &staging_stat)
                    || stack.iter().any(|parent| same_dir(&stat, &parent.stat))
                {
                    return Err(Error::runtime(
                        "fs.copy_dir: encountered a source directory cycle or the staging directory",
                    ));
                }
                fs::create_dir(&output).map_err(failure)?;
                let source = Dir::new(child).map_err(fd_failure)?;
                stack.push(Directory {
                    source,
                    stat,
                    output,
                });
            }
            FileType::RegularFile => {
                let opened =
                    fd::openat(source_fd, name, OPEN_FILE, Mode::empty()).map_err(fd_failure)?;
                let mut input = fs::File::from(opened);
                let metadata = input.metadata().map_err(failure)?;
                if !metadata.is_file() {
                    return Err(Error::runtime(
                        "fs.copy_dir: source file changed during copy",
                    ));
                }
                let mut target = fs::File::create_new(&output).map_err(failure)?;
                write::copy_regular_file(&mut input, &mut target, &metadata).map_err(failure)?;
            }
            FileType::Symlink => {
                let target = fd::readlinkat(source_fd, name, Vec::new()).map_err(fd_failure)?;
                std::os::unix::fs::symlink(OsStr::from_bytes(target.to_bytes()), &output)
                    .map_err(failure)?;
            }
            _ => {
                return Err(Error::runtime(format!(
                    "fs.copy_dir: unsupported source entry {name:?}"
                )));
            }
        }
    }

    let mut changed = 0;
    let result = (|| {
        for (directory, mode) in &directory_modes {
            InterruptHandle::check_active()?;
            fs::set_permissions(directory, fs::Permissions::from_mode(*mode)).map_err(failure)?;
            changed += 1;
        }
        InterruptHandle::check_active()?;
        // A same-parent rename also works when the copied root is read-only.
        rename::rename_noreplace(&staged, &destination).map_err(failure)
    })();
    if result.is_ok() {
        let _ = staging.keep();
    } else {
        // Restore access to directories from parents to children so staging can be removed.
        for (directory, _) in directory_modes[..changed].iter().rev() {
            let _ = fs::set_permissions(directory, fs::Permissions::from_mode(0o700));
        }
    }
    result
}

fn prepare(source: &Path, destination: &Path) -> io::Result<(Dir, PathBuf)> {
    if !fs::symlink_metadata(source)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a directory at the source",
        ));
    }
    let source_dir = Dir::new(fd::openat(CWD, source, OPEN_DIRECTORY, Mode::empty())?)?;
    let destination = write::resolve_destination(destination)?;
    let parent = destination
        .parent()
        .expect("resolved destination has a parent");
    if parent.starts_with(source.canonicalize()?) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cannot copy a directory into itself",
        ));
    }
    match fs::symlink_metadata(&destination) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "destination already exists",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok((source_dir, destination)),
        Err(error) => Err(error),
    }
}

fn same_dir(left: &Stat, right: &Stat) -> bool {
    left.st_dev == right.st_dev && left.st_ino == right.st_ino
}
