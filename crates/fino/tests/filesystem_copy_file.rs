use std::{cell::RefCell, fs, path::PathBuf, process::Command, rc::Rc};

use fino::{
    Entry,
    mlua::{self, Function, Lua, Table},
};

const PAYLOAD: &[u8] = b"payload\0\xff\n";

fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/runtime-compat/fino-copy-file.luau")
}

fn run_example(lua: &Lua, provider: Table, args: &[&str]) -> mlua::Result<String> {
    lua.globals()
        .raw_set("print", lua.create_function(|_, _: String| Ok(()))?)?;
    let ctx = lua.create_table_from([("fs", provider)])?;
    let args = lua.create_sequence_from(args.iter().copied())?;
    let Entry::Script(script) = fino::load_entry(lua, &example())? else {
        panic!("expected the file copy script");
    };
    script.call((ctx, args))
}

#[test]
fn checked_cli_and_embedded_host_copy_files_and_preserve_targets() -> mlua::Result<()> {
    fino::check_file(&example()).unwrap();
    let lua = Lua::new();
    for cli in [true, false] {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::write(root.join("source"), PAYLOAD)?;
        fs::write(root.join("default-target"), b"default")?;
        fs::write(root.join("overwrite-target"), b"overwrite")?;
        fs::write(root.join("self"), b"self")?;
        let root_arg = root.to_str().unwrap();
        #[cfg(unix)]
        let symlinks = {
            use std::os::unix::fs::{PermissionsExt, symlink};

            fs::set_permissions(root.join("source"), fs::Permissions::from_mode(0o751))?;
            fs::set_permissions(
                root.join("overwrite-target"),
                fs::Permissions::from_mode(0o600),
            )?;
            fs::write(root.join("link-target-default"), b"keep by default")?;
            fs::write(root.join("link-target-overwrite"), b"keep on overwrite")?;
            fs::create_dir(root.join("dir-target"))?;
            fs::write(root.join("dir-target/sentinel"), b"directory")?;
            let symlinks = [
                ("source-link", "source"),
                ("dangling-source", "missing"),
                ("to-link-default", "link-target-default"),
                ("to-link-overwrite", "link-target-overwrite"),
                ("to-dangling", "absent-target"),
                ("to-dir-link", "dir-target"),
                ("from-dir-link", "dir-target"),
            ];
            for (link, target) in symlinks {
                symlink(target, root.join(link))?;
            }
            symlinks
        };
        #[cfg(unix)]
        let (args, expected) = (
            vec![root_arg, "links"],
            "ok error ok ok error ok error error error error error error",
        );
        #[cfg(not(unix))]
        let (args, expected) = (vec![root_arg], "ok error ok ok error");
        if cli {
            let output = Command::new(env!("CARGO_BIN_EXE_fino"))
                .arg(example())
                .args(&args)
                .output()?;
            assert!(output.status.success(), "{output:?}");
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), expected);
        } else {
            assert_eq!(
                run_example(&lua, fino::disk_filesystem(&lua)?, &args)?,
                expected
            );
        }
        for path in ["source", "fresh", "overwrite-target"] {
            assert!(fs::symlink_metadata(root.join(path))?.is_file());
            assert_eq!(fs::read(root.join(path))?, PAYLOAD);
        }
        assert_eq!(fs::read(root.join("default-target"))?, b"default");
        assert_eq!(fs::read(root.join("self"))?, b"self");
        assert!(!root.join("missing-output").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            for name in ["fresh", "overwrite-target", "from-link"] {
                let metadata = fs::symlink_metadata(root.join(name))?;
                assert!(metadata.is_file());
                assert_eq!(metadata.permissions().mode() & 0o777, 0o751);
            }
            assert_eq!(fs::read(root.join("from-link"))?, PAYLOAD);
            assert_eq!(
                fs::read(root.join("link-target-default"))?,
                b"keep by default"
            );
            assert_eq!(
                fs::read(root.join("link-target-overwrite"))?,
                b"keep on overwrite"
            );
            assert_eq!(fs::read(root.join("dir-target/sentinel"))?, b"directory");
            for path in ["from-dangling", "absent-target", "from-dir-copy"] {
                assert_eq!(
                    fs::symlink_metadata(root.join(path)).unwrap_err().kind(),
                    std::io::ErrorKind::NotFound
                );
            }
            for (link, target) in symlinks {
                assert_eq!(fs::read_link(root.join(link))?, PathBuf::from(target));
            }
        }
        let entries = fs::read_dir(root)?.collect::<Result<Vec<_>, _>>()?;
        assert!(entries.iter().all(|entry| {
            !entry
                .file_name()
                .to_string_lossy()
                .starts_with(".fino-copy-")
        }));
    }
    Ok(())
}

#[test]
fn a_virtual_host_can_supply_only_copy_file() -> mlua::Result<()> {
    let lua = Lua::new();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let recorded = calls.clone();
    let provider = lua.create_table_from([(
        "copy_file",
        lua.create_function(
            move |_, (source, destination, options): (String, String, Option<Table>)| {
                let overwrite = options
                    .map(|table| table.raw_get::<bool>("overwrite"))
                    .transpose()?;
                recorded.borrow_mut().push((source, destination, overwrite));
                Ok(())
            },
        )?,
    )])?;
    assert_eq!(run_example(&lua, provider, &["virtual"])?, "ok ok ok ok ok");
    let calls = calls.borrow();
    assert_eq!(
        calls
            .iter()
            .map(|(source, dest, flag)| (source.as_str(), dest.as_str(), *flag))
            .collect::<Vec<_>>(),
        [
            ("virtual/source", "virtual/fresh", None),
            ("virtual/source", "virtual/default-target", None),
            ("virtual/source", "virtual/overwrite-target", Some(true)),
            ("virtual/self", "virtual/self", Some(true)),
            ("virtual/missing", "virtual/missing-output", Some(false)),
        ]
    );
    Ok(())
}

#[test]
fn checker_and_disk_provider_reject_invalid_options() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let invalid = temp.path().join("invalid.luau");
    fs::write(
        &invalid,
        r#"--!strict
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)
fs.copy_file(ctx, "source", "destination", {overwrite = 1})
"#,
    )?;
    let error = fino::check_file(&invalid).unwrap_err();
    assert!(
        error.contains("number") && error.contains("boolean"),
        "{error}"
    );

    let lua = Lua::new();
    let copy: Function = fino::disk_filesystem(&lua)?.raw_get("copy_file")?;
    let source = temp.path().join("source");
    let destination = temp.path().join("destination");
    fs::write(&source, PAYLOAD)?;
    let source = source.to_str().unwrap();
    let path = destination.to_str().unwrap();
    let invalid = lua.create_table_from([("overwrite", 1)])?;
    let error = copy.call::<()>((source, path, invalid)).unwrap_err();
    assert!(error.to_string().contains("boolean overwrite"), "{error}");
    let error = copy.call::<()>((source, path, true)).unwrap_err();
    assert!(error.to_string().contains("options table"), "{error}");
    let error = copy.call::<()>((source, format!("{path}/"))).unwrap_err();
    assert!(
        error.to_string().contains("expected a file path"),
        "{error}"
    );
    assert!(!destination.exists());
    Ok(())
}
