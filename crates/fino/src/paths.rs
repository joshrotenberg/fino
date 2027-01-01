use std::{
    borrow::Cow,
    ffi::{OsStr, OsString},
    path::{Component, MAIN_SEPARATOR_STR, Path, PathBuf, Prefix},
};

use mlua::{BorrowedStr, Error, Lua, Table, Value};

pub(crate) fn path_string(value: &Value, operation: &str) -> mlua::Result<BorrowedStr> {
    let Value::String(path) = value else {
        return Err(Error::runtime(format!("{operation} expects a string path")));
    };
    path.to_str()
        .map_err(|_| Error::runtime(format!("{operation} expects a UTF-8 path")))
}

/// Create a `ctx.path` provider for lexical operations on UTF-8 paths under
/// this OS's path rules.
pub fn native_paths(lua: &Lua) -> mlua::Result<Table> {
    let paths = lua.create_table()?;
    paths.raw_set(
        "join",
        lua.create_function(|lua, (base, child): (Value, Value)| {
            let base = path_string(&base, "path.join")?;
            let child = path_string(&child, "path.join")?;
            let joined = Path::new(base.as_ref()).join(child.as_ref());
            lua.create_string(joined.as_os_str().as_encoded_bytes())
        })?,
    )?;
    paths.raw_set(
        "normalize",
        lua.create_function(|lua, value: Value| {
            let value = path_string(&value, "path.normalize")?;
            let normalized = normalize(Path::new(value.as_ref()));
            lua.create_string(normalized.as_encoded_bytes())
        })?,
    )?;
    paths.raw_set(
        "basename",
        lua.create_function(|lua, value: Value| {
            let value = path_string(&value, "path.basename")?;
            Path::new(value.as_ref())
                .file_name()
                .map(|name| lua.create_string(name.as_encoded_bytes()))
                .transpose()
        })?,
    )?;
    paths.raw_set(
        "dirname",
        lua.create_function(|lua, value: Value| {
            let value = path_string(&value, "path.dirname")?;
            let parent = dirname(Path::new(value.as_ref()));
            lua.create_string(parent.as_os_str().as_encoded_bytes())
        })?,
    )?;
    Ok(paths)
}

fn normalize(path: &Path) -> OsString {
    let rooted = path.has_root();
    let mut prefix = None;
    let mut parts: Vec<&OsStr> = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(value) => {
                if value.kind().is_verbatim() || matches!(value.kind(), Prefix::DeviceNS(_)) {
                    return path.as_os_str().to_owned();
                }
                prefix = Some(value.as_os_str());
            }
            Component::RootDir | Component::CurDir => {}
            Component::Normal(part) => parts.push(part),
            Component::ParentDir => {
                if parts.last().is_some_and(|part| *part != OsStr::new("..")) {
                    parts.pop();
                } else if !rooted {
                    parts.push(component.as_os_str());
                }
            }
        }
    }

    let mut result = prefix.map_or_else(OsString::new, OsStr::to_owned);
    if rooted {
        result.push(MAIN_SEPARATOR_STR);
    } else if cfg!(windows)
        && prefix.is_none()
        && parts.first().is_some_and(|part| {
            matches!(
                Path::new(part).components().next(),
                Some(Component::Prefix(_))
            )
        })
    {
        // Keep a drive-like component relative if earlier components cancel out.
        result.push(".");
        result.push(MAIN_SEPARATOR_STR);
    }
    // Append components as text. PathBuf::push could interpret a Windows
    // component such as "C:foo" as a new drive-relative path.
    for (index, part) in parts.into_iter().enumerate() {
        if index != 0 {
            result.push(MAIN_SEPARATOR_STR);
        }
        result.push(part);
    }
    if result.is_empty() {
        result.push(".");
    }
    result
}

fn dirname(path: &Path) -> Cow<'_, Path> {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => Cow::Borrowed(parent),
        None if path.has_root()
            || matches!(path.components().next(), Some(Component::Prefix(_))) =>
        {
            Cow::Owned(PathBuf::from(normalize(path)))
        }
        _ => Cow::Borrowed(Path::new(".")),
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn normalization_preserves_windows_prefix_and_root_semantics() {
        for (input, expected) in [
            (r"C:a\..", r"C:"),
            (r"C:a\..\..", r"C:.."),
            (r"C:\..\x", r"C:\x"),
            (r"\..\x", r"\x"),
            (r"\\srv\share\a\..", r"\\srv\share\"),
            (r"\\?\C:\a\..\b", r"\\?\C:\a\..\b"),
            (r"\\.\COM1", r"\\.\COM1"),
            (r"a\..\C:foo", r".\C:foo"),
        ] {
            assert_eq!(
                normalize(Path::new(input)),
                OsStr::new(expected),
                "{input:?}"
            );
        }
    }

    #[test]
    fn filename_and_parent_follow_windows_components() -> mlua::Result<()> {
        let lua = Lua::new();
        let paths = native_paths(&lua)?;
        let basename: mlua::Function = paths.raw_get("basename")?;
        let dirname: mlua::Function = paths.raw_get("dirname")?;
        for (input, name, parent) in [
            (r"C:", None, r"C:"),
            (r"C:foo", Some("foo"), r"C:"),
            (r"C:\", None, r"C:\"),
            (r"\\srv\share", None, r"\\srv\share\"),
            (r"\\.\COM1", None, r"\\.\COM1"),
        ] {
            assert_eq!(
                basename.call::<Option<String>>(input)?.as_deref(),
                name,
                "{input:?}"
            );
            assert_eq!(dirname.call::<String>(input)?, parent, "{input:?}");
        }
        Ok(())
    }
}
