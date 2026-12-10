use std::{fs, io, path::Path};

pub(super) enum TargetKind {
    File,
    Directory,
}

pub(super) fn create(target: &Path, link: &Path, kind: TargetKind) -> io::Result<()> {
    #[cfg(unix)]
    {
        let _ = kind;
        std::os::unix::fs::symlink(target, link)
    }
    #[cfg(windows)]
    match kind {
        TargetKind::File => std::os::windows::fs::symlink_file(target, link),
        TargetKind::Directory => std::os::windows::fs::symlink_dir(target, link),
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (target, link, kind);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "creating a symlink is unavailable on this platform",
        ))
    }
}

pub(super) fn duplicate(source: &Path, link: &Path, kind: fs::FileType) -> io::Result<()> {
    #[cfg(windows)]
    let target_kind = {
        use std::os::windows::fs::FileTypeExt;

        if kind.is_symlink_dir() {
            TargetKind::Directory
        } else {
            TargetKind::File
        }
    };
    #[cfg(not(windows))]
    let target_kind = {
        let _ = kind;
        TargetKind::File
    };
    create(&fs::read_link(source)?, link, target_kind)
}
