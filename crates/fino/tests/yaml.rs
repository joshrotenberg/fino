use std::{fs, path::Path, process::Command};

use fino::{
    Entry,
    mlua::{self, Function, Lua, Table, Value},
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/runtime-compat/fino-yaml.luau"
);
const RESULT: &str = "nested configuration and located parse error";

#[test]
fn strict_fixture_runs_in_cli_and_caller_owned_vm() -> mlua::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    for args in [vec!["check", FIXTURE], vec![FIXTURE]] {
        let out = Command::new(cli).args(&args).output()?;
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        if args.len() == 1 {
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), RESULT);
        }
    }
    let lua = Lua::new();
    let Entry::Script(entry) = fino::load_entry(&lua, Path::new(FIXTURE))? else {
        panic!("expected script")
    };
    assert_eq!(entry.call::<String>(())?, RESULT);
    Ok(())
}

#[test]
fn decode_exposes_recursive_types_and_rejects_invalid_strict_calls() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("types.luau");
    let prefix = "--!strict\nlocal y = require('@fino/yaml')\n";
    fs::write(
        &path,
        format!(
            "{prefix}local v: y.Value = y.decode('x: 1')\nlocal n: y.Null = y.null\nreturn v, n"
        ),
    )?;
    fino::check_file(&path).unwrap();
    for bad in [
        "y.decode(123)",
        "local n: number = y.decode('[]')",
        "y.null = y.null",
    ] {
        fs::write(&path, format!("{prefix}{bad}"))?;
        let err = fino::check_file(&path).unwrap_err();
        assert!(err.contains("TypeError") && err.contains(bad), "{err}");
    }
    Ok(())
}

#[test]
fn scalar_styles_scalar_roots_and_null_identity() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("scalars.luau");
    fs::write(
        &path,
        r#"
local y = require("@fino/yaml")
local d = y.decode
assert(d("---\n...") == y.null and d("~") == y.null)
local map = d("a: Null\nb: \nc: {kind: 'null'}")
assert(map.a == y.null and map.b == y.null and map.c ~= y.null and map.d == nil)
assert(table.isfrozen(y.null) and y.null.kind == "null")
local a = d("[Null, false, ~]")
assert(#a == 3 and a[1] == y.null and a[3] == y.null)
assert(d("0x10") == 16 and d("0o17") == 15 and d("+003") == 3 and d("-1.5e2") == -150)
assert(d("9007199254740991") == 9007199254740991 and d("-9007199254740991") == -9007199254740991)
assert(d("TrUe") == "TrUe" and d("OFF") == "OFF" and d("2026-12-10") == "2026-12-10")
assert(d("'False'") == "False" and d("|-\n  null") == "null" and d(">-\n  a\n  b") == "a b")
assert(d([["x\u0001y"]]) == "x" .. string.char(1) .. "y")
local keys = d("{123: a, true: b, '': c, é: d}")
assert(keys["123"] == "a" and keys["true"] == "b" and keys[""] == "c" and keys["é"] == "d")
return {}
"#,
    )?;
    fino::load_module(&Lua::new(), &path)?;
    Ok(())
}

#[test]
fn rejects_unsupported_data_at_a_source_location_and_bounds_input() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("module.luau");
    fs::write(&path, "return require('@fino/yaml')")?;
    let lua = Lua::new();
    let decode: Function = fino::load_module(&lua, &path)?.raw_get("decode")?;
    for (input, why) in [
        ("", "expected one YAML document"),
        ("a: x\u{1}y", "line 1, column 5: invalid literal"),
        ("\"x\u{7f}y\"", "line 1, column 3: invalid literal"),
        ("a: 1\r\né: x\u{0}", "line 2, column 5: invalid literal"),
        ("[1", "line 1, column 3:"),
        ("a: 1\r\nb: [é", "line 2, column 6:"),
        ("a: null\n'a': 2", "line 2, column 1: duplicate mapping key"),
        ("a: 1\n---\nb: 2", "line 2, column 1: multiple"),
        ("[&x hi, *x]", "anchors, aliases and explicit tags"),
        ("x: !!str 1", "anchors, aliases and explicit tags"),
        ("x: !custom []", "anchors, aliases and explicit tags"),
        ("{[a,b]: c}", "mapping keys must be untagged scalar text"),
        ("é: [a, }", "line 1, column 8:"),
        ("n: 0x20000000000000", "integer exceeds"),
        ("n: -9007199254740992", "integer exceeds"),
        ("99999999999999999999999999", "integer exceeds"),
        ("n: 1e400", "non-finite"),
        ("n: .NaN", "non-finite"),
    ] {
        let err = decode.call::<Value>(input).unwrap_err().to_string();
        assert!(
            err.contains("yaml.decode: line ") && err.contains(why),
            "{input:?}: {err}"
        );
    }
    let nested = |n| format!("{}true{}", "[".repeat(n), "]".repeat(n));
    decode.call::<Value>(nested(64))?;
    for (input, why) in [
        (
            Value::String(lua.create_string(nested(65))?),
            "nesting exceeds",
        ),
        (
            Value::String(lua.create_string(vec![b'x'; 16 * 1024 * 1024 + 1])?),
            "exceeds 16 MiB",
        ),
        (Value::String(lua.create_string([0xff])?), "valid UTF-8"),
        (Value::Boolean(false), "expects a string"),
    ] {
        let err = decode.call::<Value>(input).unwrap_err().to_string();
        assert!(err.contains(why), "{err}");
    }
    Ok(())
}

#[test]
fn a_collection_in_brackets_has_a_size_limit() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("module.luau");
    fs::write(&path, "return require('@fino/yaml')")?;
    let lua = Lua::new();
    let decode: Function = fino::load_module(&lua, &path)?.raw_get("decode")?;
    let list = |items: usize| format!("[{}0]", "0,".repeat(items - 1));
    let length = |input: String| decode.call::<Table>(input).map(|list| list.raw_len());
    // The opening bracket and the marks around the document count too.
    assert_eq!(length(list(999_990))?, 999_990);
    for (input, at) in [
        (list(1_000_001), "line 1, column 1:"),
        (format!("- a\n- {}\n", list(1_000_001)), "line 2, column 3:"),
        (format!("{{a: {}}}", list(1_000_001)), "line 1, column 1:"),
        (format!("{{{}: 1}}", list(1_000_001)), "line 1, column 1:"),
        (list(1_000_001).replace("0,", "[],"), "line 1, column 1:"),
    ] {
        let error = decode.call::<Value>(input).unwrap_err().to_string();
        assert!(error.contains("in brackets has too many items"), "{error}");
        assert!(error.contains(at), "{error}");
    }
    // A list after `key:` and text of any length are not held back.
    let map: Table = decode.call(format!("a: {}", list(1_100_000)))?;
    assert_eq!(map.raw_get::<Table>("a")?.raw_len(), 1_100_000);
    for text in [
        format!("['{}']", "a,".repeat(2_100_000)),
        format!("- |\n{}", "  [\n".repeat(2_100_000)),
        format!("- {}", "a,".repeat(2_100_000)),
        format!("{}- a", "# [\n".repeat(2_100_000)),
    ] {
        assert_eq!(length(text)?, 1);
    }
    Ok(())
}
