use std::{cell::RefCell, fs, rc::Rc};

use fino::{
    Entry,
    mlua::{self, Function, Lua},
};

#[cfg(unix)]
#[test]
fn checked_cli_and_embedded_host_create_and_read_symlinks() -> mlua::Result<()> {
    use std::{path::PathBuf, process::Command};

    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples/runtime-compat/fino-symlinks.luau");
    fino::check_file(&script).unwrap();
    let lua = Lua::new();
    lua.globals()
        .raw_set("print", lua.create_function(|_, _: String| Ok(()))?)?;
    for cli in [true, false] {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::create_dir(root.join("links"))?;
        fs::create_dir(root.join("directory"))?;
        fs::write(root.join("file"), b"payload")?;
        fs::write(root.join("directory/sentinel"), b"directory")?;
        let expected = "ok ok ok ok error error error error error error";
        if cli {
            let output = Command::new(env!("CARGO_BIN_EXE_fino"))
                .arg(&script)
                .arg(root)
                .output()?;
            assert!(output.status.success(), "{output:?}");
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), expected);
        } else {
            let ctx = lua.create_table_from([("fs", fino::disk_filesystem(&lua)?)])?;
            let args = lua.create_sequence_from([root.to_str().unwrap()])?;
            let Entry::Script(entry) = fino::load_entry(&lua, &script)? else {
                panic!("expected the symbolic link fixture");
            };
            assert_eq!(entry.call::<String>((ctx, args))?, expected);
        }
        assert_eq!(
            fs::read_link(root.join("links/absolute"))?,
            root.join("file")
        );
        assert_eq!(
            fs::read_link(root.join("links/relative"))?.as_os_str(),
            ".././file"
        );
        assert_eq!(
            fs::read_link(root.join("links/dangling"))?,
            PathBuf::from("../missing")
        );
        assert!(!root.join("missing").exists());
        assert!(!root.join("absent").exists());
        assert!(!root.join("links/empty-target").exists());
        assert!(!root.join("links/trailing").exists());
        assert_eq!(fs::read(root.join("file"))?, b"payload");
        assert_eq!(
            fs::read(root.join("links/directory/sentinel"))?,
            b"directory"
        );
    }
    Ok(())
}

#[test]
fn an_embedded_host_can_supply_only_symlink_and_read_link() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("virtual.luau");
    fs::write(
        &script,
        r#"--!strict
-- fino: script
local fs = require("@fino/fs")
local ctx = require("@fino/host").arguments(...)
fs.symlink(ctx, "../missing", "virtual/shortcut", "file")
return fs.read_link(ctx, "virtual/shortcut")
"#,
    )?;
    fino::check_file(&script).unwrap();
    let lua = Lua::new();
    let provider = lua.create_table()?;
    let link = Rc::new(RefCell::new(None::<String>));
    let recorded = link.clone();
    provider.raw_set(
        "symlink",
        lua.create_function(move |_, (target, name, kind): (String, String, String)| {
            assert_eq!(name, "virtual/shortcut");
            assert_eq!(kind, "file");
            *recorded.borrow_mut() = Some(target);
            Ok(())
        })?,
    )?;
    provider.raw_set(
        "read_link",
        lua.create_function(move |_, name: String| {
            assert_eq!(name, "virtual/shortcut");
            Ok(link.borrow().clone().expect("expected the virtual symlink"))
        })?,
    )?;
    let ctx = lua.create_table_from([("fs", provider)])?;
    let args = lua.create_table()?;
    let Entry::Script(entry) = fino::load_entry(&lua, &script)? else {
        panic!("expected a virtual symlink fixture");
    };
    assert_eq!(entry.call::<String>((ctx, args))?, "../missing");
    Ok(())
}

#[test]
fn both_checker_and_disk_provider_validate_symlink_kinds() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("invalid.luau");
    fs::write(
        &script,
        r#"--!strict
local fs = require("@fino/fs")
local ctx = require("@fino/host").arguments(...)
fs.symlink(ctx, "target", "link", "other")
"#,
    )?;
    let error = fino::check_file(&script).unwrap_err();
    assert!(
        error.contains("other") && error.contains("directory"),
        "{error}"
    );

    let lua = Lua::new();
    let create: Function = fino::disk_filesystem(&lua)?.raw_get("symlink")?;
    let link = temp.path().join("link");
    let at = link.to_str().unwrap();
    let error = create.call::<()>(("target", at, "other")).unwrap_err();
    assert!(error.to_string().contains("target kind"), "{error}");
    let error = create.call::<()>(("target\0suffix", at)).unwrap_err();
    assert!(error.to_string().contains("without NUL"), "{error}");
    assert_eq!(
        link.symlink_metadata().unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn read_link_rejects_non_utf8_target_without_lossy_conversion() -> mlua::Result<()> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt, os::unix::fs::symlink};

    let temp = tempfile::tempdir()?;
    let raw_target = OsStr::from_bytes(b"missing-\xff");
    let link = temp.path().join("link");
    symlink(raw_target, &link)?;
    let lua = Lua::new();
    let read: Function = fino::disk_filesystem(&lua)?.raw_get("read_link")?;
    let error = read.call::<String>(link.to_str().unwrap()).unwrap_err();
    assert!(
        error.to_string().contains("link target is not UTF-8"),
        "{error}"
    );
    assert_eq!(fs::read_link(link)?.as_os_str(), raw_target);
    Ok(())
}
