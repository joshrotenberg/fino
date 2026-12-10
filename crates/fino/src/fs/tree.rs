#[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
mod posix;

#[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
pub(super) use posix::copy_dir;

#[cfg(not(any(target_vendor = "apple", target_os = "linux", target_os = "android")))]
pub(super) fn copy_dir(_: &std::path::Path, _: &std::path::Path, _: bool) -> mlua::Result<()> {
    Err(mlua::Error::runtime(
        "fs.copy_dir: the disk provider does not support directory copies on this platform",
    ))
}
