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

mod cleanup;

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

pub(in crate::fs) fn copy_dir(
    source: &Path,
    destination: &Path,
    overwrite: bool,
) -> mlua::Result<()> {
    let failure = |error: io::Error| {
        Error::runtime(format!(
            "fs.copy_dir {source:?} to {destination:?}: {error}"
        ))
    };
    let fd_failure = |error: rustix::io::Errno| failure(error.into());
    InterruptHandle::check_cleanup_active()?;
    let (source_dir, destination) = prepare(source, destination, overwrite).map_err(failure)?;
    let parent = destination
        .parent()
        .expect("resolved destination has a parent");
    let staging = tempfile::Builder::new()
        .prefix(".fino-copy-dir-")
        // Owner-only until the copy has its final modes, whatever the umask is.
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)
        .map_err(failure)?;
    let staged = staging.path().to_path_buf();
    let staging_stat = fd::stat(&staged).map_err(fd_failure)?;
    let source_stat = fd::fstat(source_dir.fd().map_err(fd_failure)?).map_err(fd_failure)?;

    let mut stack = vec![Directory {
        source: source_dir,
        stat: source_stat,
        output: staged.clone(),
    }];
    let mut directory_modes = Vec::new();
    while let Some(directory) = stack.last_mut() {
        InterruptHandle::check_cleanup_active()?;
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
                #[cfg(test)]
                tests::copied(&output);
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

    // The copied root is visited last. A root its owner can write gets its mode in
    // staging like every other directory. On Apple platforms, macOS 15 refuses an exclusive rename of a
    // directory its owner cannot write, even within one parent, so such a root is
    // published with the staging mode, 0700, and gets its mode afterwards. That
    // mode goes through a descriptor opened before publication, so it reaches the
    // copied directory even if the destination path is replaced.
    let (root, root_mode) = directory_modes.pop().expect("copied root");
    debug_assert_eq!(root, staged);
    #[allow(clippy::useless_conversion, reason = "mode_t differs by platform")]
    let late_mode = Mode::from_raw_mode(fd::RawMode::try_from(root_mode).expect("permission bits"));
    // Linux and Android rename a read-only directory within one parent, so only
    // Apple platforms defer.
    let late_root = if !cfg!(target_vendor = "apple") || late_mode.contains(Mode::WUSR) {
        directory_modes.push((root, root_mode));
        None
    } else {
        Some(fd::openat(CWD, &staged, OPEN_DIRECTORY, Mode::empty()).map_err(fd_failure)?)
    };
    let mut changed = 0;
    let result = (|| {
        for (directory, mode) in &directory_modes {
            InterruptHandle::check_cleanup_active()?;
            fs::set_permissions(directory, fs::Permissions::from_mode(*mode)).map_err(failure)?;
            changed += 1;
        }
        InterruptHandle::check_cleanup_active()?;
        match rename::rename_noreplace(&staged, &destination) {
            Ok(()) => Ok(false),
            Err(error) if overwrite && error.kind() == io::ErrorKind::AlreadyExists => {
                validate_replacement(source, &source_stat, &destination).map_err(failure)?;
                InterruptHandle::check_cleanup_active()?;
                fd::renameat_with(CWD, &staged, CWD, &destination, fd::RenameFlags::EXCHANGE)
                    .map_err(fd_failure)?;
                Ok(true)
            }
            Err(error) => Err(failure(error)),
        }
    })();
    match result {
        Ok(exchanged) => {
            // From here the copy is published. The staging path is either gone or holds
            // the previous destination, so neither failure below may roll staging back.
            let displaced = staging.keep();
            if let Some(root) = late_root
                && let Err(error) = fd::fchmod(&root, late_mode)
            {
                let error = io::Error::from(error);
                // Keep the previous destination: the caller is told the copy failed.
                return Err(Error::runtime(if exchanged {
                    format!(
                        "fs.copy_dir: {destination:?} was replaced, but applying its mode failed: {error}. The previous entry is at {displaced:?}"
                    )
                } else {
                    format!(
                        "fs.copy_dir: {destination:?} was published, but applying its mode failed: {error}"
                    )
                }));
            }
            if exchanged {
                cleanup::remove_displaced(&displaced, &source_stat).map_err(|error| {
                    Error::runtime(format!(
                        "fs.copy_dir: destination {destination:?} was replaced, but removing the previous entry at {displaced:?} failed: {error}"
                    ))
                })?;
            }
            Ok(())
        }
        Err(error) => {
            // Restore access to directories from parents to children so staging can be removed.
            for (directory, _) in directory_modes[..changed].iter().rev() {
                let _ = fs::set_permissions(directory, fs::Permissions::from_mode(0o700));
            }
            Err(error)
        }
    }
}

fn prepare(source: &Path, destination: &Path, overwrite: bool) -> io::Result<(Dir, PathBuf)> {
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
    let source = source.canonicalize()?;
    if parent.starts_with(&source) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cannot copy a directory into itself",
        ));
    }
    if overwrite && source.starts_with(&destination) {
        return Err(overlapping_trees());
    }
    match fs::symlink_metadata(&destination) {
        Ok(_) if overwrite => Ok((source_dir, destination)),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "destination already exists",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok((source_dir, destination)),
        Err(error) => Err(error),
    }
}

fn validate_replacement(source: &Path, original: &Stat, destination: &Path) -> io::Result<()> {
    let destination_stat = fd::lstat(destination)?;
    if FileType::from_raw_mode(destination_stat.st_mode) == FileType::Directory {
        let source = source.canonicalize()?;
        let source_stat = fd::stat(&source)?;
        if !same_dir(original, &source_stat) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "source directory changed before replacement",
            ));
        }
        // Check identities as well as paths because Linux can expose the same tree
        // through more than one mount.
        for ancestor in source.ancestors() {
            if same_dir(&destination_stat, &fd::stat(ancestor)?) {
                return Err(overlapping_trees());
            }
        }
        cleanup::validate_displaced(destination, original)?;
    }
    Ok(())
}

fn overlapping_trees() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "cannot replace the source directory or one of its ancestors",
    )
}

fn same_dir(left: &Stat, right: &Stat) -> bool {
    left.st_dev == right.st_dev && left.st_ino == right.st_ino
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use super::*;
    use crate::Interrupted;

    type Checkpoint = Box<dyn FnOnce(&Path)>;

    thread_local! {
        static COPIED: Cell<Option<Checkpoint>> = const { Cell::new(None) };
    }

    /// Runs what a test placed after a file reached the staged copy.
    pub(super) fn copied(output: &Path) {
        if let Some(run) = COPIED.take() {
            run(output);
        }
    }

    #[test]
    fn an_interruption_while_copy_dir_stages_leaves_the_destination() -> mlua::Result<()> {
        let dir = tempfile::tempdir()?;
        let (source, destination) = (dir.path().join("source"), dir.path().join("destination"));
        fs::create_dir(&source)?;
        fs::write(source.join("one"), "x")?;
        fs::write(source.join("two"), "x")?;
        fs::create_dir(&destination)?;
        fs::write(destination.join("old"), "kept")?;
        let interrupt = InterruptHandle::default();
        let staging = Rc::new(Cell::new(None::<PathBuf>));
        COPIED.set(Some(Box::new({
            let (interrupt, staging) = (interrupt.clone(), staging.clone());
            move |output| {
                assert!(output.exists());
                staging.set(output.parent().map(Path::to_owned));
                assert!(interrupt.request());
            }
        })));
        let error = interrupt
            .run(|| copy_dir(&source, &destination, true))
            .unwrap_err();
        assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
        let staging = staging.take().expect("a file was staged");
        let name = staging.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with(".fino-copy-dir-"), "{name}");
        assert!(!staging.exists());
        let left: Vec<_> = fs::read_dir(&destination)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<_>>()?;
        assert_eq!(left, ["old"]);
        assert_eq!(fs::read_to_string(destination.join("old"))?, "kept");
        Ok(())
    }
}
