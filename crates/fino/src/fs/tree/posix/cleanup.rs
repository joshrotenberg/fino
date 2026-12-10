use std::{
    ffi::{CString, OsStr},
    io,
    os::{
        fd::{AsFd, BorrowedFd},
        unix::ffi::OsStrExt,
    },
    path::Path,
};

use rustix::fs::{self as fd, AtFlags, CWD, Dir, FileType, Mode, Stat};

use super::{OPEN_DIRECTORY, same_dir};

struct Directory {
    stream: Dir,
    name: CString,
    stat: Stat,
    original_mode: Option<Mode>,
}

impl Directory {
    fn allow_removal(&mut self) -> io::Result<()> {
        let mode = Mode::from_raw_mode(self.stat.st_mode);
        if self.stat.st_uid == rustix::process::geteuid().as_raw() && !mode.contains(Mode::RWXU) {
            fd::fchmod(self.stream.fd()?, mode | Mode::RWXU)?;
            self.original_mode = Some(mode);
        }
        Ok(())
    }

    fn restore_mode(&self) {
        if let Some(mode) = self.original_mode
            && let Ok(directory) = self.stream.fd()
        {
            let _ = fd::fchmod(directory, mode);
        }
    }
}

pub(super) fn validate_displaced(path: &Path, source: &Stat) -> io::Result<()> {
    let parent = path.parent().expect("destination has a parent");
    let name = path.file_name().expect("destination has a name");
    let parent = fd::openat(CWD, parent, OPEN_DIRECTORY, Mode::empty())?;
    let mount = mount_id(parent.as_fd(), &fd::fstat(&parent)?)?;
    let name = CString::new(name.as_bytes())?;
    let mut pending = vec![open_directory(parent.as_fd(), name, source, mount)?];
    while let Some(directory) = pending.last_mut() {
        let Some(entry) = directory.stream.next() else {
            pending.pop();
            continue;
        };
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let parent = directory.stream.fd()?;
        let stat = fd::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
        if FileType::from_raw_mode(stat.st_mode) == FileType::Directory {
            let child = open_directory(parent, name.to_owned(), source, mount)?;
            pending.push(child);
        }
    }
    Ok(())
}

pub(super) fn remove_displaced(path: &Path, source: &Stat) -> io::Result<()> {
    let parent = path.parent().expect("staging path has a parent");
    let name = path.file_name().expect("staging path has a name");
    let parent = fd::openat(CWD, parent, OPEN_DIRECTORY, Mode::empty())?;
    let stat = fd::statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::Directory {
        return Ok(fd::unlinkat(&parent, name, AtFlags::empty())?);
    }

    let mount = mount_id(parent.as_fd(), &fd::fstat(&parent)?)?;
    let name = CString::new(name.as_bytes())?;
    let mut root = open_directory(parent.as_fd(), name, source, mount)?;
    root.allow_removal()?;
    let mut pending = vec![root];
    let result = remove_contents(&mut pending, parent.as_fd(), source, mount);
    if result.is_err() {
        for directory in pending.iter().rev() {
            directory.restore_mode();
        }
    }
    result
}

fn remove_contents(
    pending: &mut Vec<Directory>,
    root_parent: BorrowedFd<'_>,
    source: &Stat,
    mount: u64,
) -> io::Result<()> {
    while let Some(directory) = pending.last_mut() {
        let Some(entry) = directory.stream.next() else {
            let finished = pending.pop().expect("visited directory");
            let result = (|| -> io::Result<()> {
                let parent = match pending.last() {
                    Some(parent) => parent.stream.fd()?,
                    None => root_parent,
                };
                let current = fd::statat(parent, &finished.name, AtFlags::SYMLINK_NOFOLLOW)?;
                if !same_dir(&finished.stat, &current) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "displaced directory moved during cleanup",
                    ));
                }
                Ok(fd::unlinkat(parent, &finished.name, AtFlags::REMOVEDIR)?)
            })();
            if result.is_err() {
                finished.restore_mode();
            }
            result?;
            continue;
        };
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let parent = directory.stream.fd()?;
        let stat = fd::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
        if FileType::from_raw_mode(stat.st_mode) == FileType::Directory {
            let mut child = open_directory(parent, name.to_owned(), source, mount)?;
            child.allow_removal()?;
            pending.push(child);
        } else {
            fd::unlinkat(parent, name, AtFlags::empty())?;
        }
    }
    Ok(())
}

fn open_directory(
    parent: BorrowedFd<'_>,
    name: CString,
    source: &Stat,
    mount: u64,
) -> io::Result<Directory> {
    let opened = fd::openat(parent, &name, OPEN_DIRECTORY, Mode::empty())?;
    let stat = fd::fstat(&opened)?;
    if same_dir(source, &stat) || mount_id(opened.as_fd(), &stat)? != mount {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "destination tree contains the source or a mount point at {:?}",
                OsStr::from_bytes(name.to_bytes())
            ),
        ));
    }

    let stream = Dir::new(opened)?;
    Ok(Directory {
        stream,
        name,
        stat,
        original_mode: None,
    })
}

#[cfg(target_vendor = "apple")]
fn mount_id(_: BorrowedFd<'_>, stat: &Stat) -> io::Result<u64> {
    Ok(stat.st_dev as u64)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn mount_id(directory: BorrowedFd<'_>, _: &Stat) -> io::Result<u64> {
    use std::{fs, os::fd::AsRawFd};

    if let Ok(stat) = fd::statx(directory, c"", AtFlags::EMPTY_PATH, fd::StatxFlags::MNT_ID)
        && stat.stx_mask & fd::StatxFlags::MNT_ID.bits() != 0
    {
        return Ok(stat.stx_mnt_id);
    }
    // Older kernels may expose mount identities only through the open descriptor.
    let info = fs::read_to_string(format!("/proc/self/fdinfo/{}", directory.as_raw_fd()))?;
    info.lines()
        .find_map(|line| line.strip_prefix("mnt_id:")?.trim().parse().ok())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "cannot identify the directory mount",
            )
        })
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt};

    use super::*;

    #[test]
    fn cleanup_protects_the_source_and_restores_permissions_on_error() -> io::Result<()> {
        let temporary = tempfile::tempdir()?;
        let displaced = temporary.path().join("displaced");
        let source = displaced.join("source");
        fs::create_dir_all(&source)?;
        fs::write(source.join("keep"), b"source data")?;
        fs::set_permissions(&displaced, fs::Permissions::from_mode(0o500))?;
        let result = remove_displaced(&displaced, &fd::stat(&source)?);
        let mode = fs::metadata(&displaced)?.permissions().mode() & 0o777;
        fs::set_permissions(&displaced, fs::Permissions::from_mode(0o700))?;
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(mode, 0o500);
        assert_eq!(fs::read(source.join("keep"))?, b"source data");
        Ok(())
    }
}
