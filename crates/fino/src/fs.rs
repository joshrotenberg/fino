use std::{
    fs, io,
    path::{Path, is_separator},
    time::UNIX_EPOCH,
};

use mlua::{BorrowedStr, Error, Lua, MaybeSend, Table, Value};

use crate::paths::path_string;
pub use read::bounded_file_reader;

mod glob;
mod read;
mod rename;
mod symlink;
mod temporary;
mod tree;
#[cfg(feature = "host")]
mod watch;
mod write;

fn path_error(operation: &str, path: &str, error: io::Error) -> Error {
    Error::runtime(format!("{operation} {path:?}: {error}"))
}

fn has_final_name(path: &str) -> bool {
    Path::new(path).file_name().is_some() && path.rsplit(is_separator).next() != Some(".")
}

fn boolean_option(options: Value, operation: &str, name: &str) -> mlua::Result<bool> {
    let options = match options {
        Value::Nil => return Ok(false),
        Value::Table(options) => options,
        _ => {
            return Err(Error::runtime(format!(
                "{operation} expects an options table"
            )));
        }
    };
    let enabled = match options.raw_get::<Value>(name)? {
        Value::Nil => false,
        Value::Boolean(value) => value,
        _ => {
            return Err(Error::runtime(format!(
                "{operation} expects a boolean {name} option"
            )));
        }
    };
    options.for_each::<Value, Value>(|key, _| match key {
        Value::String(key) if key == name => Ok(()),
        Value::String(key) => Err(Error::runtime(format!(
            "{operation}: unknown option {key:?}"
        ))),
        _ => Err(Error::runtime(format!(
            "{operation}: option keys must be strings"
        ))),
    })?;
    Ok(enabled)
}

fn mkdir(_: &Lua, (path, options): (Value, Value)) -> mlua::Result<()> {
    let path = path_string(&path, "fs.mkdir")?;
    if path.is_empty() {
        return Err(Error::runtime("fs.mkdir expects a non-empty path"));
    }
    let parents = boolean_option(options, "fs.mkdir", "parents")?;
    crate::InterruptHandle::check_cleanup_active()?;
    let result = if parents {
        fs::create_dir_all(path.as_ref())
    } else {
        fs::create_dir(path.as_ref())
    };
    result.map_err(|error| path_error("fs.mkdir", &path, error))
}

fn rmdir(_: &Lua, (path, options): (Value, Value)) -> mlua::Result<()> {
    let path = path_string(&path, "fs.rmdir")?;
    let recursive = boolean_option(options, "fs.rmdir", "recursive")?;
    // A trailing separator can make the OS look through a final symlink.
    let trimmed = path.trim_end_matches(is_separator);
    if !has_final_name(trimmed) {
        return Err(Error::runtime(format!(
            "fs.rmdir {path:?}: expected a named directory"
        )));
    }
    crate::InterruptHandle::check_cleanup_active()?;
    let target = Path::new(trimmed);
    let failure = |error| path_error("fs.rmdir", &path, error);
    if !fs::symlink_metadata(target).map_err(failure)?.is_dir() {
        return Err(Error::runtime(format!(
            "fs.rmdir {path:?}: expected a directory"
        )));
    }
    let result = if recursive {
        fs::remove_dir_all(target)
    } else {
        fs::remove_dir(target)
    };
    result.map_err(failure)
}

fn remove_file(_: &Lua, path: Value) -> mlua::Result<()> {
    let path = path_string(&path, "fs.remove_file")?;
    if path.ends_with(is_separator) || !has_final_name(&path) {
        return Err(Error::runtime(format!(
            "fs.remove_file {path:?}: expected a named entry without trailing separators"
        )));
    }
    crate::InterruptHandle::check_cleanup_active()?;
    fs::remove_file(path.as_ref()).map_err(|error| path_error("fs.remove_file", &path, error))
}

fn copy_file(_: &Lua, (source, destination, options): (Value, Value, Value)) -> mlua::Result<()> {
    let source = path_string(&source, "fs.copy_file")?;
    let destination = path_string(&destination, "fs.copy_file")?;
    let overwrite = boolean_option(options, "fs.copy_file", "overwrite")?;
    crate::InterruptHandle::check_cleanup_active()?;
    write::copy_file(&source, &destination, overwrite).map_err(|error| {
        Error::runtime(format!(
            "fs.copy_file {source:?} to {destination:?}: {error}"
        ))
    })
}

fn copy_dir(_: &Lua, (source, destination, options): (Value, Value, Value)) -> mlua::Result<()> {
    let source = link_name(&source, "fs.copy_dir")?;
    let destination = link_name(&destination, "fs.copy_dir")?;
    let overwrite = boolean_option(options, "fs.copy_dir", "overwrite")?;
    tree::copy_dir(
        Path::new(source.as_ref()),
        Path::new(destination.as_ref()),
        overwrite,
    )
}

fn move_file(_: &Lua, (source, destination, options): (Value, Value, Value)) -> mlua::Result<()> {
    let source = path_string(&source, "fs.move_file")?;
    let destination = path_string(&destination, "fs.move_file")?;
    let overwrite = boolean_option(options, "fs.move_file", "overwrite")?;
    for path in [&source, &destination] {
        if path.ends_with(is_separator) || !has_final_name(path) || path.contains('\0') {
            return Err(Error::runtime(format!(
                "fs.move_file {path:?}: expected a named entry without trailing separators or NUL bytes"
            )));
        }
    }
    crate::InterruptHandle::check_cleanup_active()?;
    rename::move_file(&source, &destination, overwrite).map_err(|error| {
        Error::runtime(format!(
            "fs.move_file {source:?} to {destination:?}: {error}"
        ))
    })
}

fn link_name(value: &Value, operation: &str) -> mlua::Result<BorrowedStr> {
    let path = path_string(value, operation)?;
    if path.ends_with(is_separator) || !has_final_name(&path) || path.contains('\0') {
        return Err(Error::runtime(format!(
            "{operation} {path:?}: expected a named entry without trailing separators or NUL bytes"
        )));
    }
    Ok(path)
}

fn create_symlink(_: &Lua, (target, link, kind): (Value, Value, Value)) -> mlua::Result<()> {
    let target = path_string(&target, "fs.symlink")?;
    if target.is_empty() || target.contains('\0') {
        return Err(Error::runtime(
            "fs.symlink expects a non-empty target without NUL bytes",
        ));
    }
    let link = link_name(&link, "fs.symlink")?;
    let kind = match kind {
        Value::Nil => symlink::TargetKind::File,
        Value::String(kind) if kind.as_bytes().as_ref() == b"file" => symlink::TargetKind::File,
        Value::String(kind) if kind.as_bytes().as_ref() == b"directory" => {
            symlink::TargetKind::Directory
        }
        _ => {
            return Err(Error::runtime(
                "fs.symlink expects target kind 'file' or 'directory'",
            ));
        }
    };
    crate::InterruptHandle::check_cleanup_active()?;
    symlink::create(Path::new(target.as_ref()), Path::new(link.as_ref()), kind)
        .map_err(|error| Error::runtime(format!("fs.symlink {link:?} to {target:?}: {error}")))
}

fn read_link(_: &Lua, value: Value) -> mlua::Result<String> {
    let path = link_name(&value, "fs.read_link")?;
    crate::InterruptHandle::check_cleanup_active()?;
    let target =
        fs::read_link(path.as_ref()).map_err(|error| path_error("fs.read_link", &path, error))?;
    target
        .into_os_string()
        .into_string()
        .map_err(|_| Error::runtime(format!("fs.read_link {path:?}: link target is not UTF-8")))
}

fn hard_link(_: &Lua, (source, link): (Value, Value)) -> mlua::Result<()> {
    let source = link_name(&source, "fs.hard_link")?;
    let link = link_name(&link, "fs.hard_link")?;
    crate::InterruptHandle::check_cleanup_active()?;
    let (source_path, link_path) = (Path::new(source.as_ref()), Path::new(link.as_ref()));
    #[cfg(all(unix, not(any(target_os = "espidf", target_os = "redox"))))]
    let result = {
        use rustix::fs::{AtFlags, CWD, linkat};

        linkat(CWD, source_path, CWD, link_path, AtFlags::SYMLINK_FOLLOW).map_err(io::Error::from)
    };
    #[cfg(windows)]
    let result = fs::hard_link(source_path, link_path);
    #[cfg(not(any(
        windows,
        all(unix, not(any(target_os = "espidf", target_os = "redox")))
    )))]
    let result = fs::canonicalize(source_path).and_then(|path| fs::hard_link(path, link_path));
    result.map_err(|error| Error::runtime(format!("fs.hard_link {source:?} to {link:?}: {error}")))
}

fn kind(file_type: fs::FileType) -> &'static str {
    if file_type.is_file() {
        "file"
    } else if file_type.is_dir() {
        "directory"
    } else if file_type.is_symlink() {
        "symlink"
    } else {
        "other"
    }
}

fn metadata(lua: &Lua, path: &str) -> mlua::Result<Option<Table>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(path_error("fs.metadata", path, error)),
    };
    let result = lua.create_table()?;
    result.raw_set("kind", kind(metadata.file_type()))?;
    result.raw_set("size", metadata.is_file().then_some(metadata.len()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        result.raw_set("links", metadata.nlink())?;
        result.raw_set("mode", metadata.mode() & 0o777)?;
    }
    result.raw_set("readonly", metadata.permissions().readonly())?;
    let modified = metadata.modified().ok().map(|time| {
        time.duration_since(UNIX_EPOCH).map_or_else(
            |before| -before.duration().as_secs_f64(),
            |after| after.as_secs_f64(),
        )
    });
    result.raw_set("modified", modified)?;
    Ok(Some(result))
}

/// Create a filesystem provider exposing `read(path) -> string`. Place it
/// at `ctx.fs` to use the `@fino/fs` library. Paths are UTF-8 and the file's
/// bytes are passed through as a Luau string.
pub fn filesystem(
    lua: &Lua,
    read: impl Fn(&str) -> io::Result<Vec<u8>> + MaybeSend + 'static,
) -> mlua::Result<Table> {
    let fs = lua.create_table()?;
    fs.raw_set(
        "read",
        lua.create_function(move |lua, value: Value| {
            let path = path_string(&value, "fs.read")?;
            crate::InterruptHandle::check_cleanup_active()?;
            let contents = read(&path).map_err(|error| path_error("fs.read", &path, error))?;
            lua.create_string(contents)
        })?,
    )?;
    Ok(fs)
}

/// Create a disk-backed `ctx.fs` with byte reads and writes, metadata, file operations,
/// directory operations, globbing, and scope-owned temporary paths and watches.
pub fn disk_filesystem(lua: &Lua) -> mlua::Result<Table> {
    let provider = lua.create_table()?;
    provider.raw_set("read", read::whole_file_reader(lua)?)?;
    provider.raw_set(
        "read_bounded",
        bounded_file_reader(lua, |path| fs::File::open(path))?,
    )?;
    provider.raw_set(
        "write",
        lua.create_function(|_, (path, contents): (Value, Value)| {
            let path = path_string(&path, "fs.write")?;
            let Value::String(contents) = contents else {
                return Err(Error::runtime("fs.write expects a byte string"));
            };
            crate::InterruptHandle::check_cleanup_active()?;
            write::replace(&path, &contents.as_bytes())
                .map_err(|error| path_error("fs.write", &path, error))
        })?,
    )?;
    provider.raw_set(
        "write_new",
        lua.create_function(|_, (path, contents, mode): (Value, Value, Value)| {
            let path = path_string(&path, "fs.write_new")?;
            let Value::String(contents) = contents else {
                return Err(Error::runtime("fs.write_new expects a byte string"));
            };
            let mode = match mode {
                Value::Integer(mode) if (0..=0o777).contains(&mode) => mode as u32,
                Value::Number(mode) if mode.fract() == 0.0 && (0.0..=511.0).contains(&mode) => {
                    mode as u32
                }
                _ => {
                    return Err(Error::runtime(
                        "fs.write_new expects an integer mode from 0 through 511",
                    ));
                }
            };
            crate::InterruptHandle::check_cleanup_active()?;
            write::create_new(&path, &contents.as_bytes(), mode)
                .map_err(|error| path_error("fs.write_new", &path, error))
        })?,
    )?;
    provider.raw_set("mkdir", lua.create_function(mkdir)?)?;
    provider.raw_set("rmdir", lua.create_function(rmdir)?)?;
    provider.raw_set("remove_file", lua.create_function(remove_file)?)?;
    provider.raw_set("copy_file", lua.create_function(copy_file)?)?;
    provider.raw_set("copy_dir", lua.create_function(copy_dir)?)?;
    provider.raw_set("move_file", lua.create_function(move_file)?)?;
    provider.raw_set("symlink", lua.create_function(create_symlink)?)?;
    provider.raw_set("read_link", lua.create_function(read_link)?)?;
    provider.raw_set("hard_link", lua.create_function(hard_link)?)?;
    provider.raw_set(
        "metadata",
        lua.create_function(|lua, value: Value| {
            let path = path_string(&value, "fs.metadata")?;
            crate::InterruptHandle::check_cleanup_active()?;
            metadata(lua, &path)
        })?,
    )?;
    provider.raw_set(
        "list",
        lua.create_function(|lua, value: Value| {
            let path = path_string(&value, "fs.list")?;
            let failure = |error| path_error("fs.list", &path, error);
            crate::InterruptHandle::check_cleanup_active()?;
            let mut found = Vec::new();
            for entry in fs::read_dir(path.as_ref()).map_err(failure)? {
                crate::InterruptHandle::check_cleanup_active()?;
                let entry = entry.map_err(failure)?;
                let file_type = entry.file_type().map_err(failure)?;
                let name = entry.file_name().into_string().map_err(|name| {
                    Error::runtime(format!(
                        "fs.list {:?}: entry {name:?} has a non-UTF-8 name",
                        path.as_ref()
                    ))
                })?;
                found.push((name, kind(file_type)));
            }
            // By bytes, as Luau compares strings.
            found.sort_unstable();
            let (name_key, kind_key) = (lua.create_string("name")?, lua.create_string("kind")?);
            let entries = lua.create_table_with_capacity(found.len(), 0)?;
            for (index, (name, kind)) in found.into_iter().enumerate() {
                let entry = lua.create_table_with_capacity(0, 2)?;
                entry.raw_set(&name_key, name)?;
                entry.raw_set(&kind_key, kind)?;
                entries.raw_set(index + 1, entry)?;
            }
            Ok(entries)
        })?,
    )?;
    provider.raw_set("glob", lua.create_function(glob::matching_files)?)?;
    provider.raw_set("temp_dir", lua.create_function(temporary::dir)?)?;
    provider.raw_set("temp_file", lua.create_function(temporary::file)?)?;
    #[cfg(feature = "host")]
    provider.raw_set("watch", lua.create_function(watch::begin)?)?;
    Ok(provider)
}
