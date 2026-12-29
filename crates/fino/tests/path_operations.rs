use fino::mlua::{self, Lua, Value};

#[cfg(unix)]
#[test]
fn strict_path_workload_matches_in_the_cli_and_embedded_vm() -> mlua::Result<()> {
    use std::{cell::RefCell, path::Path, process::Command, rc::Rc};

    use fino::{Entry, mlua::LuaString};
    use serde_json::{Value as Json, json};

    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/runtime-compat/fino-paths.luau");
    fino::check_file(&script).map_err(mlua::Error::runtime)?;
    let checked = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg("check")
        .arg(&script)
        .output()?;
    assert!(checked.status.success(), "{checked:?}");
    let cli = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(&script)
        .output()?;
    assert!(cli.status.success() && cli.stderr.is_empty(), "{cli:?}");

    let lua = Lua::new();
    let ctx = lua.create_table()?;
    ctx.raw_set("path", fino::native_paths(&lua)?)?;
    let output = Rc::new(RefCell::new(Vec::new()));
    let captured = output.clone();
    let io = lua.create_table()?;
    io.raw_set(
        "write_line",
        lua.create_function(move |_, bytes: LuaString| {
            let mut output = captured.borrow_mut();
            output.extend_from_slice(&bytes.as_bytes());
            output.push(b'\n');
            Ok(())
        })?,
    )?;
    ctx.raw_set("io", io)?;
    let Entry::Script(entry) = fino::load_entry(&lua, &script)? else {
        panic!("expected a path workload script");
    };
    entry.call::<()>((ctx, lua.create_table()?))?;
    assert_eq!(output.borrow().as_slice(), cli.stdout);

    let rows: Vec<Json> = serde_json::from_slice(&cli.stdout).unwrap();
    for expected in [
        json!(["", ".", false, "."]),
        json!(["/", "/", false, "/"]),
        json!(["/../../x", "/x", "x", "/../.."]),
        json!(["a/../..", "..", false, "a/.."]),
        json!(["a/.", "a", "a", "."]),
        json!(["café/🧪.txt", "café/🧪.txt", "🧪.txt", "café"]),
        json!([
            "missing/../path-compat.txt",
            "path-compat.txt",
            "path-compat.txt",
            "missing/.."
        ]),
    ] {
        assert!(rows.contains(&expected), "missing {expected}");
    }
    Ok(())
}

#[test]
fn an_embedded_join_only_provider_still_satisfies_the_typed_wrapper() -> mlua::Result<()> {
    let source = r#"--!strict
local path = require("@fino/path")
local ctx = {path = {join = function(a: string, b: string): string return a .. "|" .. b end}}
return path.join(ctx, "left", "right")
"#;
    fino::check_inline(fino::InlineLanguage::Luau, source).map_err(mlua::Error::runtime)?;
    let lua = Lua::new();
    let entry = fino::load_inline(&lua, fino::InlineLanguage::Luau, source)?;
    assert_eq!(entry.call::<String>(())?, "left|right");
    Ok(())
}

#[test]
fn native_path_operations_require_utf8_strings() -> mlua::Result<()> {
    let lua = Lua::new();
    let paths = fino::native_paths(&lua)?;
    for operation in ["normalize", "basename", "dirname"] {
        let function: mlua::Function = paths.raw_get(operation)?;
        let error = function.call::<Value>(42).unwrap_err().to_string();
        assert!(
            error.contains(&format!("path.{operation} expects a string path")),
            "{error}"
        );
        let bytes = lua.create_string([0xff])?;
        let error = function.call::<Value>(bytes).unwrap_err().to_string();
        assert!(
            error.contains(&format!("path.{operation} expects a UTF-8 path")),
            "{error}"
        );
    }
    Ok(())
}
