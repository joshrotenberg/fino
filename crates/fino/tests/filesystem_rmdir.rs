use std::{cell::RefCell, fs, path::PathBuf, process::Command, rc::Rc};

use fino::{
    Entry,
    mlua::{self, Function, Lua, Table},
};

const EXPECTED: &str = "ok error ok error error error error";

fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/runtime-compat/fino-rmdir.luau")
}

fn run_example(lua: &Lua, provider: Table, root: &str) -> mlua::Result<String> {
    lua.globals()
        .raw_set("print", lua.create_function(|_, _: String| Ok(()))?)?;
    let ctx = lua.create_table_from([("fs", provider)])?;
    let args = lua.create_sequence_from([root])?;
    let Entry::Script(script) = fino::load_entry(lua, &example())? else {
        panic!("expected the directory removal script");
    };
    script.call((ctx, args))
}

#[test]
fn checked_cli_and_embedded_host_remove_directories() -> mlua::Result<()> {
    fino::check_file(&example()).unwrap();
    let lua = Lua::new();
    for cli in [true, false] {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::create_dir(root.join("empty"))?;
        for path in ["nonempty", "tree/nested"] {
            let directory = root.join(path);
            fs::create_dir_all(&directory)?;
            fs::write(directory.join("sentinel"), b"control")?;
        }
        fs::write(root.join("file"), b"control")?;
        if cli {
            let output = Command::new(env!("CARGO_BIN_EXE_fino"))
                .arg(example())
                .arg(root)
                .output()?;
            assert!(output.status.success(), "{output:?}");
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), EXPECTED);
        } else {
            assert_eq!(
                run_example(&lua, fino::disk_filesystem(&lua)?, root.to_str().unwrap())?,
                EXPECTED
            );
        }
        assert!(!root.join("empty").exists());
        assert!(!root.join("tree").exists());
        assert_eq!(fs::read(root.join("nonempty/sentinel"))?, b"control");
        assert_eq!(fs::read(root.join("file"))?, b"control");
    }
    Ok(())
}

#[test]
fn a_virtual_host_can_supply_only_rmdir() -> mlua::Result<()> {
    let lua = Lua::new();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let recorded = calls.clone();
    let provider = lua.create_table()?;
    provider.raw_set(
        "rmdir",
        lua.create_function(move |_, (path, options): (String, Option<Table>)| {
            let recursive = options
                .map(|table| table.raw_get::<bool>("recursive"))
                .transpose()?;
            recorded.borrow_mut().push((path, recursive));
            Ok(())
        })?,
    )?;
    assert_eq!(
        run_example(&lua, provider, "virtual")?,
        "ok ok ok ok ok ok ok"
    );
    let calls = calls.borrow();
    assert_eq!(
        calls
            .iter()
            .map(|(path, flag)| (path.as_str(), *flag))
            .collect::<Vec<_>>(),
        [
            ("virtual/empty", None),
            ("virtual/nonempty", None),
            ("virtual/tree/", Some(true)),
            ("virtual/missing", Some(false)),
            ("virtual/missing", Some(true)),
            ("virtual/file", None),
            ("virtual/file", Some(true)),
        ]
    );
    Ok(())
}

#[test]
fn checks_option_types_and_rejects_unnamed_targets() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("invalid.luau");
    fs::write(
        &script,
        r#"--!strict
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)
fs.rmdir(ctx, "keep", {recursive = 1})
"#,
    )?;
    let error = fino::check_file(&script).unwrap_err();
    assert!(
        error.contains("number") && error.contains("boolean"),
        "{error}"
    );

    let lua = Lua::new();
    let rmdir: Function = fino::disk_filesystem(&lua)?.raw_get("rmdir")?;
    let keep = temp.path().join("keep");
    fs::create_dir(&keep)?;
    fs::write(keep.join("sentinel"), b"control")?;
    let target = keep.to_str().unwrap();
    let invalid = lua.create_table_from([("recursive", 1)])?;
    let error = rmdir.call::<()>((target, invalid)).unwrap_err();
    assert!(error.to_string().contains("boolean recursive"), "{error}");
    let error = rmdir.call::<()>((target, true)).unwrap_err();
    assert!(error.to_string().contains("options table"), "{error}");

    let options = lua.create_table_from([("recursive", true)])?;
    for path in [
        String::new(),
        format!("{target}/./"),
        format!("{target}/../"),
    ] {
        let error = rmdir.call::<()>((path, options.clone())).unwrap_err();
        assert!(
            error.to_string().contains("expected a named directory"),
            "{error}"
        );
    }
    assert_eq!(fs::read(keep.join("sentinel"))?, b"control");
    Ok(())
}

#[cfg(unix)]
#[test]
fn recursive_removal_preserves_symlink_targets() -> mlua::Result<()> {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let outside = root.join("outside");
    fs::create_dir(&outside)?;
    let sentinel = outside.join("sentinel");
    fs::write(&sentinel, b"control")?;
    let tree = root.join("tree");
    fs::create_dir(&tree)?;
    symlink(&outside, tree.join("link"))?;
    symlink(&outside, root.join("link"))?;
    symlink(root.join("missing"), root.join("dangling"))?;

    let lua = Lua::new();
    let rmdir: Function = fino::disk_filesystem(&lua)?.raw_get("rmdir")?;
    let recursive = lua.create_table_from([("recursive", true)])?;
    for path in ["link", "link/", "link/./", "dangling"] {
        let target = root.join(path);
        assert!(
            rmdir
                .call::<()>((target.to_str().unwrap(), recursive.clone()))
                .is_err(),
            "{target:?}"
        );
    }
    for path in ["link", "dangling"] {
        assert!(fs::symlink_metadata(root.join(path))?.is_symlink());
    }
    assert_eq!(fs::read(&sentinel)?, b"control");
    rmdir.call::<()>((tree.to_str().unwrap(), recursive))?;
    assert!(!tree.exists());
    assert_eq!(fs::read(&sentinel)?, b"control");
    Ok(())
}
