use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use mlua::{AnyUserData, Error, Lua, Value};
use tempfile::Builder;

use super::path_string;
use crate::{InterruptHandle, task_resources::ResourceOwner};

pub(super) fn dir(_: &Lua, (owner, parent): (AnyUserData, Value)) -> mlua::Result<String> {
    const OPERATION: &str = "fs.temp_dir";
    let owner = owner.borrow::<ResourceOwner>()?;
    let parent = resolve_parent(&parent, OPERATION)?;
    let mut builder = Builder::new();
    builder.prefix(".fino-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let dir = builder
        .tempdir_in(&parent)
        .map_err(|error| Error::runtime(format!("{OPERATION} {parent:?}: {error}")))?;
    let path = output_path(dir.path(), OPERATION)?;
    owner.register(move || finish(dir.close(), OPERATION))?;
    Ok(path)
}

pub(super) fn file(_: &Lua, (owner, parent): (AnyUserData, Value)) -> mlua::Result<String> {
    const OPERATION: &str = "fs.temp_file";
    let owner = owner.borrow::<ResourceOwner>()?;
    let parent = resolve_parent(&parent, OPERATION)?;
    let file = Builder::new()
        .prefix(".fino-")
        .tempfile_in(&parent)
        .map_err(|error| Error::runtime(format!("{OPERATION} {parent:?}: {error}")))?
        .into_temp_path();
    let path = output_path(&file, OPERATION)?;
    owner.register(move || finish(file.close(), OPERATION))?;
    Ok(path)
}

fn resolve_parent(value: &Value, operation: &str) -> mlua::Result<PathBuf> {
    InterruptHandle::check_cleanup_active()?;
    let path = if value.is_nil() {
        env::temp_dir()
    } else {
        PathBuf::from(path_string(value, operation)?.as_ref())
    };
    fs::canonicalize(&path)
        .map_err(|error| Error::runtime(format!("{operation} {path:?}: {error}")))
}

fn output_path(path: &Path, operation: &str) -> mlua::Result<String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::runtime(format!("{operation}: temporary path {path:?} is not UTF-8")))
}

fn finish(result: io::Result<()>, operation: &str) -> mlua::Result<()> {
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(Error::runtime(format!("{operation} cleanup: {error}"))),
    }
}
