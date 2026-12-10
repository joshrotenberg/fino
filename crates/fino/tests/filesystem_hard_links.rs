use std::{cell::RefCell, fs, path::PathBuf, process::Command, rc::Rc};

use fino::{
    Entry,
    mlua::{self, Function, Lua},
};

#[test]
fn checked_cli_and_embedded_host_share_file_contents_until_replacement() -> mlua::Result<()> {
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples/runtime-compat/fino-hard-links.luau");
    fino::check_file(&script).unwrap();
    let lua = Lua::new();
    lua.globals()
        .raw_set("print", lua.create_function(|_, _: String| Ok(()))?)?;
    let disk = fino::disk_filesystem(&lua)?;
    for cli in [true, false] {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let source = root.join("source");
        let linked = root.join("linked");
        fs::write(&source, b"original\0\xff")?;
        fs::write(root.join("occupied"), b"occupied")?;
        fs::create_dir(root.join("folder"))?;
        let root_path = root.to_str().unwrap();
        #[cfg(unix)]
        let (args, expected) = {
            use std::os::unix::fs::symlink;

            fs::write(root.join("link-target"), b"target")?;
            symlink("link-target", root.join("source-symlink"))?;
            symlink("missing-target", root.join("source-dangling"))?;
            symlink("missing-destination", root.join("blocked-link"))?;
            (
                vec![root_path, "symlinks"],
                "ok error error error error error error error error ok error",
            )
        };
        #[cfg(not(unix))]
        let (args, expected) = (
            vec![root_path],
            "ok error error error error error error error",
        );
        if cli {
            let output = Command::new(env!("CARGO_BIN_EXE_fino"))
                .arg(&script)
                .args(&args)
                .output()?;
            assert!(output.status.success(), "{output:?}");
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), expected);
        } else {
            let ctx = lua.create_table_from([("fs", disk.clone())])?;
            let args = lua.create_sequence_from(args)?;
            let Entry::Script(entry) = fino::load_entry(&lua, &script)? else {
                panic!("expected the hard link fixture");
            };
            assert_eq!(entry.call::<String>((ctx, args))?, expected);
        }
        assert_eq!(fs::read(&linked)?, b"original\0\xff");
        assert_eq!(fs::read(root.join("occupied"))?, b"occupied");
        assert!(root.join("folder").is_dir());
        for path in [
            "from-missing",
            "from-directory",
            "missing-parent",
            "trailing-source",
            "trailing-destination",
            "from-dangling",
            "missing-target",
            "missing-destination",
        ] {
            assert_eq!(
                fs::symlink_metadata(root.join(path)).unwrap_err().kind(),
                std::io::ErrorKind::NotFound,
                "{path}"
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;

            assert_eq!(source.metadata()?.ino(), linked.symlink_metadata()?.ino());
            assert_eq!(source.metadata()?.nlink(), 2);
            let followed = root.join("from-symlink").symlink_metadata()?;
            assert!(followed.is_file());
            assert_eq!(followed.ino(), root.join("link-target").metadata()?.ino());
            assert_eq!(
                fs::read_link(root.join("blocked-link"))?,
                PathBuf::from("missing-destination")
            );
        }

        fs::write(&linked, b"changed in place")?;
        assert_eq!(fs::read(&source)?, b"changed in place");
        let write: Function = disk.raw_get("write")?;
        write.call::<()>((source.to_str().unwrap(), "replaced by rename"))?;
        assert_eq!(fs::read(&source)?, b"replaced by rename");
        assert_eq!(fs::read(&linked)?, b"changed in place");

        let remove: Function = disk.raw_get("remove_file")?;
        remove.call::<()>(linked.to_str().unwrap())?;
        assert!(!linked.exists());
        assert_eq!(fs::read(&source)?, b"replaced by rename");
    }
    Ok(())
}

#[test]
fn a_virtual_host_can_supply_only_hard_link() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("virtual.luau");
    fs::write(
        &script,
        r#"--!strict
-- fino: script
local fs = require("@fino/fs")
local ctx = require("@fino/host").arguments(...)
fs.hard_link(ctx, "virtual/source", "virtual/alias")
"#,
    )?;
    fino::check_file(&script).unwrap();
    let lua = Lua::new();
    let names = Rc::new(RefCell::new(None));
    let recorded = names.clone();
    let provider = lua.create_table_from([(
        "hard_link",
        lua.create_function(move |_, (source, link): (String, String)| {
            *recorded.borrow_mut() = Some((source, link));
            Ok(())
        })?,
    )])?;
    let ctx = lua.create_table_from([("fs", provider)])?;
    let args = lua.create_table()?;
    let Entry::Script(entry) = fino::load_entry(&lua, &script)? else {
        panic!("expected the virtual hard link fixture");
    };
    entry.call::<()>((ctx, args))?;
    assert_eq!(
        names
            .borrow()
            .as_ref()
            .map(|(source, link)| (source.as_str(), link.as_str())),
        Some(("virtual/source", "virtual/alias"))
    );
    Ok(())
}

#[test]
fn checks_types_and_rejects_nul_in_link_names() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("invalid.luau");
    fs::write(
        &script,
        r#"--!strict
local fs = require("@fino/fs")
local ctx = require("@fino/host").arguments(...)
fs.hard_link(ctx, "source", 42)
"#,
    )?;
    let error = fino::check_file(&script).unwrap_err();
    assert!(
        error.contains("number") && error.contains("string"),
        "{error}"
    );

    let lua = Lua::new();
    let hard_link: Function = fino::disk_filesystem(&lua)?.raw_get("hard_link")?;
    let source = temp.path().join("source");
    let link = temp.path().join("alias");
    fs::write(&source, b"control")?;
    let invalid = format!("{}\0ignored", link.display());
    let error = hard_link
        .call::<()>((source.to_str().unwrap(), invalid))
        .unwrap_err();
    assert!(error.to_string().contains("NUL bytes"), "{error}");
    assert!(!link.exists());
    assert_eq!(fs::read(source)?, b"control");
    Ok(())
}
