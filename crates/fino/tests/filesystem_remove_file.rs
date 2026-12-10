use std::{cell::RefCell, fs, path::PathBuf, process::Command, rc::Rc};

use fino::{
    Entry,
    mlua::{self, Function, Lua, Table},
};

fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/runtime-compat/fino-remove-file.luau")
}

fn run_example(lua: &Lua, provider: Table, args: &[&str]) -> mlua::Result<String> {
    lua.globals()
        .raw_set("print", lua.create_function(|_, _: String| Ok(()))?)?;
    let ctx = lua.create_table_from([("fs", provider)])?;
    let args = lua.create_sequence_from(args.iter().copied())?;
    let Entry::Script(script) = fino::load_entry(lua, &example())? else {
        panic!("expected the file removal script");
    };
    script.call((ctx, args))
}

#[test]
fn checked_cli_and_embedded_host_remove_files_and_preserve_symlink_targets() -> mlua::Result<()> {
    fino::check_file(&example()).unwrap();
    let lua = Lua::new();
    for cli in [true, false] {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::write(root.join("regular"), b"file")?;
        fs::create_dir(root.join("directory"))?;
        fs::write(root.join("directory/sentinel"), b"directory")?;
        let root_arg = root.to_str().unwrap();
        #[cfg(unix)]
        let (args, expected) = {
            use std::os::unix::fs::symlink;

            fs::write(root.join("file-target"), b"\x00\xff\n")?;
            fs::create_dir(root.join("dir-target"))?;
            fs::write(root.join("dir-target/sentinel"), b"target")?;
            for (link, target) in [
                ("file-link", "file-target"),
                ("dir-link", "dir-target"),
                ("dangling", "absent"),
                ("file-link-slash", "file-target"),
                ("dir-link-slash", "dir-target"),
            ] {
                symlink(target, root.join(link))?;
            }
            (
                vec![root_arg, "links"],
                "ok error error ok ok ok error error",
            )
        };
        #[cfg(not(unix))]
        let (args, expected) = (vec![root_arg], "ok error error");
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
        assert!(!root.join("regular").exists());
        assert!(!root.join("missing").exists());
        assert_eq!(fs::read(root.join("directory/sentinel"))?, b"directory");
        #[cfg(unix)]
        {
            for path in ["file-link", "dir-link", "dangling", "absent"] {
                assert_eq!(
                    fs::symlink_metadata(root.join(path)).unwrap_err().kind(),
                    std::io::ErrorKind::NotFound,
                    "{path}"
                );
            }
            assert_eq!(fs::read(root.join("file-target"))?, b"\x00\xff\n");
            assert_eq!(fs::read(root.join("dir-target/sentinel"))?, b"target");
            assert_eq!(
                fs::read_link(root.join("file-link-slash"))?,
                PathBuf::from("file-target")
            );
            assert_eq!(
                fs::read_link(root.join("dir-link-slash"))?,
                PathBuf::from("dir-target")
            );
        }
    }
    Ok(())
}

#[test]
fn an_embedded_host_can_supply_only_remove_file() -> mlua::Result<()> {
    let lua = Lua::new();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let recorded = calls.clone();
    let provider = lua.create_table_from([(
        "remove_file",
        lua.create_function(move |_, path: String| {
            recorded.borrow_mut().push(path);
            Ok(())
        })?,
    )])?;
    assert_eq!(run_example(&lua, provider, &["virtual"])?, "ok ok ok");
    assert_eq!(
        *calls.borrow(),
        ["virtual/regular", "virtual/missing", "virtual/directory"]
    );
    Ok(())
}

#[test]
fn rejects_non_string_and_non_final_paths() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let invalid = temp.path().join("invalid.luau");
    fs::write(
        &invalid,
        r#"--!strict
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)
fs.remove_file(ctx, 42)
"#,
    )?;
    let error = fino::check_file(&invalid).unwrap_err();
    assert!(
        error.contains("number") && error.contains("string"),
        "{error}"
    );

    let lua = Lua::new();
    let remove: Function = fino::disk_filesystem(&lua)?.raw_get("remove_file")?;
    let invalid = lua.create_string([255])?;
    for (value, expected) in [
        (mlua::Value::Integer(42), "string path"),
        (mlua::Value::String(invalid), "UTF-8 path"),
    ] {
        let error = remove.call::<()>(value).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
    let keep = temp.path().join("keep");
    fs::write(&keep, b"control")?;
    let path = keep.to_str().unwrap();
    for path in [
        String::new(),
        format!("{path}{}", std::path::MAIN_SEPARATOR),
        format!("{path}/."),
        format!("{path}/.."),
    ] {
        let error = remove.call::<()>(path).unwrap_err();
        assert!(
            error.to_string().contains("expected a named entry"),
            "{error}"
        );
    }
    assert_eq!(fs::read(keep)?, b"control");
    let missing = temp.path().join("missing");
    let os_error = fs::remove_file(&missing).unwrap_err();
    let path = missing.to_str().unwrap();
    let error = remove.call::<()>(path).unwrap_err();
    assert!(
        error
            .to_string()
            .contains(&format!("fs.remove_file {path:?}: {os_error}")),
        "{error}"
    );
    Ok(())
}
