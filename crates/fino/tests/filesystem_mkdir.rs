use std::{cell::RefCell, fs, path::PathBuf, process::Command, rc::Rc};

use fino::{
    Entry,
    mlua::{self, Function, Lua, Table},
};

const EXPECTED: &str = "ok error error ok ok error error error";

fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/runtime-compat/fino-mkdir.luau")
}

fn run_example(lua: &Lua, provider: Table, root: &str) -> mlua::Result<String> {
    lua.globals()
        .raw_set("print", lua.create_function(|_, _: String| Ok(()))?)?;
    let ctx = lua.create_table_from([("fs", provider)])?;
    let args = lua.create_sequence_from([root])?;
    let Entry::Script(script) = fino::load_entry(lua, &example())? else {
        panic!("expected the directory creation script");
    };
    script.call((ctx, args))
}

#[test]
fn checked_cli_and_embedded_host_create_directories() -> mlua::Result<()> {
    fino::check_file(&example()).unwrap();
    let lua = Lua::new();
    for cli in [true, false] {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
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
        assert!(root.join("leaf").is_dir());
        assert!(root.join("nested/child").is_dir());
        assert!(!root.join("missing").exists());
        assert_eq!(fs::read(root.join("file"))?, b"control");
    }
    Ok(())
}

#[test]
fn embeds_can_supply_only_mkdir() -> mlua::Result<()> {
    let lua = Lua::new();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let recorded = calls.clone();
    let provider = lua.create_table()?;
    provider.raw_set(
        "mkdir",
        lua.create_function(move |_, (path, options): (String, Option<Table>)| {
            let parents = options
                .map(|table| table.raw_get::<bool>("parents"))
                .transpose()?;
            recorded.borrow_mut().push((path, parents));
            Ok(())
        })?,
    )?;
    assert_eq!(
        run_example(&lua, provider, "virtual")?,
        "ok ok ok ok ok ok ok ok"
    );
    let calls = calls.borrow();
    assert_eq!(calls[0], ("virtual/leaf".to_owned(), None));
    assert_eq!(calls[1], ("virtual/leaf".to_owned(), Some(false)));
    assert_eq!(calls[3], ("virtual/nested/child".to_owned(), Some(true)));
    Ok(())
}

#[test]
fn invalid_parent_options_fail_at_check_time_and_on_the_disk_provider() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("invalid.luau");
    fs::write(
        &script,
        r#"--!strict
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)
fs.mkdir(ctx, "test", {parents = 1})
"#,
    )?;
    let error = fino::check_file(&script).unwrap_err();
    assert!(
        error.contains("number") && error.contains("boolean"),
        "{error}"
    );

    let lua = Lua::new();
    let mkdir: Function = fino::disk_filesystem(&lua)?.raw_get("mkdir")?;
    let target = temp.path().join("test");
    let path = target.to_str().unwrap();
    let options = lua.create_table_from([("parents", 1)])?;
    let error = mkdir.call::<()>((path, options)).unwrap_err();
    assert!(error.to_string().contains("boolean parents"), "{error}");
    let error = mkdir.call::<()>((path, true)).unwrap_err();
    assert!(error.to_string().contains("options table"), "{error}");
    assert!(!target.exists());
    let options = lua.create_table_from([("parents", true)])?;
    let error = mkdir.call::<()>(("", options)).unwrap_err();
    assert!(error.to_string().contains("non-empty path"), "{error}");
    Ok(())
}
