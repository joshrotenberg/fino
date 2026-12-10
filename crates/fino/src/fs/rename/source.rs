use std::{fs, io, path::Path};

pub(super) struct Snapshot {
    metadata: fs::Metadata,
    #[cfg(windows)]
    identity: (u32, u64),
}

impl Snapshot {
    pub(super) fn at_start(path: &Path, metadata: fs::Metadata) -> io::Result<Self> {
        #[cfg(windows)]
        {
            let handle = open_entry(path)?;
            ensure_supported_reparse_point(&handle)?;
            let snapshot = Self {
                metadata: handle.metadata()?,
                identity: windows_identity(&handle)?,
            };
            snapshot.verify_metadata(&metadata)?;
            Ok(snapshot)
        }
        #[cfg(not(windows))]
        {
            let _ = path;
            Ok(Self { metadata })
        }
    }

    pub(super) fn kind(&self) -> fs::FileType {
        self.metadata.file_type()
    }

    pub(super) fn verify_path(&self, path: &Path) -> io::Result<()> {
        #[cfg(windows)]
        {
            let handle = open_entry(path)?;
            self.verify_open_file(&handle, &handle.metadata()?)
        }
        #[cfg(not(windows))]
        self.verify_metadata(&fs::symlink_metadata(path)?)
    }

    pub(super) fn verify_open_file(
        &self,
        file: &fs::File,
        metadata: &fs::Metadata,
    ) -> io::Result<()> {
        #[cfg(windows)]
        if self.identity != windows_identity(file)? {
            return Err(source_changed());
        }
        #[cfg(not(windows))]
        let _ = file;
        self.verify_metadata(metadata)
    }

    fn verify_metadata(&self, current: &fs::Metadata) -> io::Result<()> {
        let original = &self.metadata;
        if original.file_type() != current.file_type()
            || original.len() != current.len()
            || original.modified().ok() != current.modified().ok()
        {
            return Err(source_changed());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;

            if (
                original.dev(),
                original.ino(),
                original.ctime(),
                original.ctime_nsec(),
            ) != (
                current.dev(),
                current.ino(),
                current.ctime(),
                current.ctime_nsec(),
            ) {
                return Err(source_changed());
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;

            if original.creation_time() != current.creation_time()
                || original.file_attributes() != current.file_attributes()
            {
                return Err(source_changed());
            }
        }
        Ok(())
    }
}

fn source_changed() -> io::Error {
    io::Error::other("source changed during cross-filesystem move")
}

#[cfg(unix)]
pub(super) fn stage_symlink(source: &Path, staged: &Path, _: fs::FileType) -> io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(source)?, staged)
}

#[cfg(windows)]
pub(super) fn stage_symlink(source: &Path, staged: &Path, kind: fs::FileType) -> io::Result<()> {
    use std::os::windows::fs::{FileTypeExt, symlink_dir, symlink_file};

    let target = fs::read_link(source)?;
    if kind.is_symlink_dir() {
        symlink_dir(target, staged)
    } else {
        symlink_file(target, staged)
    }
}

#[cfg(not(any(unix, windows)))]
pub(super) fn stage_symlink(_: &Path, _: &Path, _: fs::FileType) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "staging a symlink is unavailable on this platform",
    ))
}

pub(super) fn remove_entry(path: &Path, kind: fs::FileType) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;

        if kind.is_symlink_dir() {
            return fs::remove_dir(path);
        }
    }
    #[cfg(not(windows))]
    let _ = kind;
    fs::remove_file(path)
}

#[cfg(windows)]
fn open_entry(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    };

    fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(windows)]
fn ensure_supported_reparse_point(file: &fs::File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FileAttributeTagInfo,
            GetFileInformationByHandleEx,
        },
        System::SystemServices::IO_REPARSE_TAG_SYMLINK,
    };

    let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
    // The file owns a live handle and info is writable for the requested size.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileAttributeTagInfo,
            (&mut info as *mut FILE_ATTRIBUTE_TAG_INFO).cast(),
            std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        && info.ReparseTag != IO_REPARSE_TAG_SYMLINK
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "cross-filesystem moves support regular files and symbolic links on Windows",
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn windows_identity(file: &fs::File) -> io::Result<(u32, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };

    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The file owns a live handle and info is valid for writing for the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let index = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
    Ok((info.dwVolumeSerialNumber, index))
}
