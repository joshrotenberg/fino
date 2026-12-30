use std::{
    cell::RefCell,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
};

use fino::{
    Entry,
    mlua::{self, Lua, LuaString, Table},
};

/// `print` in a file run writes CRLF on Windows, like Luau's native print
/// (#213). Compare against LF there. `-i` and `-e` runs write LF everywhere,
/// so compare their output exactly.
fn lf(stdout: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        String::from_utf8_lossy(stdout)
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        stdout.to_vec()
    }
}

const EXPECTED: &[u8] = &[0, 255, 10];

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fs-write.luau")
}

fn run_example(lua: &Lua, provider: Table, destination: &str) -> mlua::Result<Table> {
    lua.globals()
        .raw_set("print", lua.create_function(|_, _: String| Ok(()))?)?;
    let ctx = lua.create_table_from([("fs", provider)])?;
    let args = lua.create_sequence_from([destination])?;
    let Entry::Script(script) = fino::load_entry(lua, &example())? else {
        panic!("expected the filesystem script");
    };
    script.call((ctx, args))
}

#[test]
fn checked_cli_and_rust_host_write_the_same_bytes() -> mlua::Result<()> {
    fino::check_file(&example()).unwrap();
    let temp = tempfile::tempdir()?;
    let cli_destination = temp.path().join("cli.bin");
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(example())
        .arg(&cli_destination)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(lf(&output.stdout), b"file 3 bytes\n");
    assert_eq!(fs::read(cli_destination)?, EXPECTED);

    let lua = Lua::new();
    let host_destination = temp.path().join("rust.bin");
    let info = run_example(
        &lua,
        fino::disk_filesystem(&lua)?,
        host_destination.to_str().unwrap(),
    )?;
    assert_eq!(info.raw_get::<String>("kind")?, "file");
    assert_eq!(info.raw_get::<u64>("size")?, 3);
    assert!(info.raw_get::<bool>("readonly").is_ok());
    assert!(info.raw_get::<f64>("modified")?.is_finite());
    assert_eq!(fs::read(host_destination)?, EXPECTED);
    Ok(())
}

#[test]
fn the_same_script_uses_a_host_owned_virtual_filesystem() -> mlua::Result<()> {
    let lua = Lua::new();
    let bytes = Rc::new(RefCell::new(None::<Vec<u8>>));
    let contents = bytes.clone();
    let provider = fino::filesystem(&lua, move |path| {
        assert_eq!(path, "virtual.bin");
        contents
            .borrow()
            .clone()
            .ok_or(io::ErrorKind::NotFound.into())
    })?;
    let contents = bytes.clone();
    provider.raw_set(
        "write",
        lua.create_function(move |_, (path, data): (String, LuaString)| {
            assert_eq!(path, "virtual.bin");
            *contents.borrow_mut() = Some(data.as_bytes().to_vec());
            Ok(())
        })?,
    )?;
    let contents = bytes.clone();
    provider.raw_set(
        "metadata",
        lua.create_function(move |lua, path: String| {
            assert_eq!(path, "virtual.bin");
            contents
                .borrow()
                .as_ref()
                .map(|data| {
                    let table = lua.create_table_from([("kind", "file")])?;
                    table.raw_set("size", data.len())?;
                    table.raw_set("readonly", false)?;
                    Ok(table)
                })
                .transpose()
        })?,
    )?;
    let info = run_example(&lua, provider, "virtual.bin")?;
    assert_eq!(info.raw_get::<u64>("size")?, 3);
    assert_eq!(bytes.borrow().as_deref(), Some(EXPECTED));
    Ok(())
}

#[cfg(unix)]
#[test]
fn replacement_keeps_unix_permissions_and_metadata_describes_links() -> mlua::Result<()> {
    use mlua::Function;
    use std::{
        io::Read,
        os::unix::fs::{PermissionsExt, symlink},
    };

    let temp = tempfile::tempdir()?;
    let target = temp.path().join("target");
    fs::write(&target, "previous")?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640))?;
    let mut previous = fs::File::open(&target)?;
    let link = temp.path().join("link");
    symlink(&target, &link)?;
    let dangling = temp.path().join("dangling");
    symlink(temp.path().join("missing"), &dangling)?;

    let lua = Lua::new();
    let disk = fino::disk_filesystem(&lua)?;
    let metadata: Function = disk.raw_get("metadata")?;
    for link in [&link, &dangling] {
        let info: Table = metadata.call(link.to_str().unwrap())?;
        assert_eq!(info.raw_get::<String>("kind")?, "symlink");
        assert_eq!(info.raw_get::<Option<u64>>("size")?, None);
    }
    let directory: Table = metadata.call(temp.path().to_str().unwrap())?;
    assert_eq!(directory.raw_get::<String>("kind")?, "directory");
    assert_eq!(directory.raw_get::<Option<u64>>("size")?, None);

    let write: Function = disk.raw_get("write")?;
    for path in [link.as_path(), temp.path()] {
        let error = write
            .call::<()>((path.to_str().unwrap(), "new"))
            .unwrap_err();
        assert!(
            error.to_string().contains("expected a regular file"),
            "{error}"
        );
    }
    let absent = temp.path().join("absent");
    let trailing_separator = format!("{}/", absent.display());
    assert!(write.call::<()>((trailing_separator, "new")).is_err());
    assert!(!absent.exists());
    assert_eq!(fs::read(&target)?, b"previous");
    write.call::<()>((target.to_str().unwrap(), lua.create_string(EXPECTED)?))?;
    assert_eq!(fs::read(&target)?, EXPECTED);
    assert_eq!(fs::metadata(&target)?.permissions().mode() & 0o777, 0o640);
    let mut old_bytes = Vec::new();
    previous.read_to_end(&mut old_bytes)?;
    assert_eq!(old_bytes, b"previous");
    fs::set_permissions(&target, fs::Permissions::from_mode(0o440))?;
    let readonly: Table = metadata.call(target.to_str().unwrap())?;
    assert!(readonly.raw_get::<bool>("readonly")?);
    let error = write
        .call::<()>((target.to_str().unwrap(), "new"))
        .unwrap_err();
    assert!(
        error.to_string().contains("destination is read-only"),
        "{error}"
    );
    assert_eq!(fs::read(&target)?, EXPECTED);
    Ok(())
}
