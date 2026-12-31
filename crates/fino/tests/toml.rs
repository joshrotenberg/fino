use std::{fs, path::Path, process::Command};

use fino::{
    Entry,
    mlua::{self, Function, Lua, Table},
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/runtime-compat/fino-toml.luau"
);
const ENCODE_FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/runtime-compat/fino-toml-encode.luau"
);
const RESULT: &str = "nested tables and arrays, located error, string dates, rejected integer";

#[test]
fn cli_checks_and_runs_the_strict_fixture() -> std::io::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    for (fixture, expected) in [
        (FIXTURE, RESULT),
        (ENCODE_FIXTURE, "configuration round trip"),
    ] {
        let checked = Command::new(cli).args(["check", fixture]).output()?;
        assert!(
            checked.status.success() && checked.stderr.is_empty(),
            "{checked:?}"
        );
        let run = Command::new(cli).arg(fixture).output()?;
        assert!(run.status.success() && run.stderr.is_empty(), "{run:?}");
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim_end(), expected);
    }
    Ok(())
}

#[test]
fn caller_owned_vm_checks_and_runs_the_same_fixture() -> mlua::Result<()> {
    let lua = Lua::new();
    for (fixture, expected) in [
        (FIXTURE, RESULT),
        (ENCODE_FIXTURE, "configuration round trip"),
    ] {
        let path = Path::new(fixture);
        fino::check_file(path).map_err(mlua::Error::runtime)?;
        let Entry::Script(entry) = fino::load_entry(&lua, path)? else {
            panic!("expected a script")
        };
        assert_eq!(entry.call::<String>(())?, expected);
    }
    Ok(())
}

#[test]
fn strict_callers_get_a_recursive_value_type_and_a_string_argument() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let entry = temp.path().join("types.luau");
    let prefix = "--!strict\nlocal toml = require('@fino/toml')\n";
    fs::write(
        &entry,
        format!(
            "{prefix}local doc: toml.Document = toml.decode('x = 2')\nlocal x: toml.Value? = doc.x\nreturn x"
        ),
    )?;
    fino::check_file(&entry).unwrap();
    for invalid in [
        "toml.decode(42)",
        "toml.encode(42)",
        "toml.encode({1, 2})",
        "toml.encode({bad = function() end} :: {[string]: () -> ()})",
        "toml.datetime(42)",
        "toml.decode = toml.decode",
        "local n: number = toml.decode('x = 2').x",
    ] {
        fs::write(&entry, format!("{prefix}{invalid}"))?;
        let error = fino::check_file(&entry).unwrap_err();
        assert!(
            error.contains("TypeError") && error.contains(invalid),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn conversion_preserves_keys_and_checks_numeric_and_input_limits() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let entry = temp.path().join("api.luau");
    fs::write(&entry, "return require('@fino/toml')")?;
    let lua = Lua::new();
    let decode: Function = fino::load_module(&lua, &entry)?.raw_get("decode")?;
    let doc: Table = decode.call(
        r#"
        "01".data = { "$__toml_private_datetime" = "literal", "" = [] }
        numbers = [0xFF_FF, -1.25e2, inf, -inf, nan]
    "#,
    )?;
    let data: Table = doc.raw_get::<Table>("01")?.raw_get("data")?;
    assert_eq!(
        data.raw_get::<String>("$__toml_private_datetime")?,
        "literal"
    );
    assert_eq!(data.raw_get::<Table>("")?.raw_len(), 0);
    let numbers: Table = doc.raw_get("numbers")?;
    assert_eq!(numbers.raw_get::<f64>(1)?, 65535.0);
    assert_eq!(numbers.raw_get::<f64>(2)?, -125.0);
    assert_eq!(numbers.raw_get::<f64>(3)?, f64::INFINITY);
    assert_eq!(numbers.raw_get::<f64>(4)?, f64::NEG_INFINITY);
    assert!(numbers.raw_get::<f64>(5)?.is_nan());

    for (source, message) in [
        ("n = 9007199254740992", "line 1, column 5: integer exceeds"),
        ("n = -9007199254740992", "line 1, column 5: integer exceeds"),
        (
            "n = 99999999999999999999",
            "line 1, column 5: integer exceeds",
        ),
        (
            "n = 0xffffffffffffffffffff",
            "line 1, column 5: integer exceeds",
        ),
        ("n = 0x", "line 1, column 5: invalid integer"),
        ("n = 0o", "line 1, column 5: invalid integer"),
        ("n = 0b", "line 1, column 5: invalid integer"),
        ("n = 1_0\u{660}", "line 1, column 5: invalid integer"),
        ("n = 1e999", "line 1, column 5: float is out of range"),
        ("n = 1\nn = 2", "line 2, column 1"),
    ] {
        let error = decode.call::<Table>(source).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
    }
    for (input, message) in [
        (lua.create_string([0xff])?, "valid UTF-8"),
        (
            lua.create_string(vec![b' '; 4 * 1024 * 1024 + 1])?,
            "exceeds 4 MiB",
        ),
    ] {
        assert!(
            decode
                .call::<Table>(input)
                .unwrap_err()
                .to_string()
                .contains(message)
        );
    }
    // Each item is two tables, or two arrays, next to the outer array.
    for item in ["{a.b=0},", "[[]],", "{a={}},"] {
        let source = |items| format!("a=[{}]", item.repeat(items));
        assert_eq!(
            decode
                .call::<Table>(source(124_999))?
                .raw_get::<Table>("a")?
                .raw_len(),
            124_999
        );
        let error = decode
            .call::<Table>(source(125_000))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("line 1, column ")
                && error.contains("document has more than 250000 tables and arrays"),
            "{error}"
        );
    }
    for source in [
        "[[a]]\n[[a.b]]\n".repeat(83_334),
        "[a.b.c]\n".repeat(83_334),
    ] {
        let error = decode.call::<Table>(source).unwrap_err().to_string();
        assert!(
            error.contains("line ") && error.contains("tables and arrays"),
            "{error}"
        );
    }
    assert!(
        decode
            .call::<Table>(42)
            .unwrap_err()
            .to_string()
            .contains("expects a string")
    );
    // Each individual dotted key and inline table meets the parser's limits.
    let path = vec!["k"; 32].join(".");
    let at_limit = format!("{path} = {{ {path} = 1 }}");
    assert!(decode.call::<Table>(at_limit).is_ok());
    let over_limit = format!("{path} = {{ {path}.k = 1 }}");
    assert!(
        decode
            .call::<Table>(over_limit)
            .unwrap_err()
            .to_string()
            .contains("value nesting exceeds 64 levels")
    );
    let header = vec!["k"; 64].join(".");
    assert!(decode.call::<Table>(format!("[{header}]\nx = 1")).is_ok());
    assert!(
        decode
            .call::<Table>(format!("[{header}.k]\nx = 1"))
            .is_err()
    );
    let error = decode.call::<Table>("[[jobs]").unwrap_err().to_string();
    assert!(
        error.contains("line 1, column") && error.contains("expected") && error.contains(']'),
        "{error}"
    );
    assert!(decode.call::<Table>("")?.is_empty());
    Ok(())
}

#[test]
fn encoded_values_have_the_expected_toml_types() -> mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("config.luau");
    fs::write(
        &entry,
        r#"
local toml = require("@fino/toml")
local json = require("@fino/json")
local doc = toml.decode("items = []\noptions = {}")
assert(json.encode(doc.items) == "{}")
local repurposed = toml.decode("list = [1]").list
table.clear(repurposed)
assert(toml.encode({list = repurposed}) == "list = []\n" and json.encode(repurposed) == "{}")
repurposed.name = "object"
assert(json.encode(repurposed) == '{"name":"object"}')
doc["."] = "snow 雪\0\r\n\""
doc.day = toml.datetime("1979-05-27")
doc.wall = toml.datetime("07:32:00")
doc.localTime = toml.datetime("1979-05-27 07:32:00")
doc.stamp = toml.datetime("1979-05-27T07:32:00.120-07:00")
assert(doc.stamp.text == "1979-05-27T07:32:00.120-07:00")
doc.text = doc.day.text
local nan = math.abs(0/0)
doc.numbers = {0, -0.0, 9007199254740991, 9007199254740992, 1e100, math.huge, -math.huge, nan, -nan}
local shared = {port = 42}
doc.nodes = toml.array({shared, shared})
return {text = toml.encode(doc)}
"#,
    )?;
    let lua = Lua::new();
    let text: String = fino::load_module(&lua, &entry)?.raw_get("text")?;
    let doc = text.parse::<toml::Table>().unwrap();
    assert!(doc["items"].as_array().unwrap().is_empty());
    assert!(doc["options"].as_table().unwrap().is_empty());
    assert_eq!(doc["."].as_str(), Some("snow 雪\0\r\n\""));
    for key in ["day", "wall", "localTime", "stamp"] {
        assert!(doc[key].is_datetime(), "{key}: {text}");
    }
    assert_eq!(doc["text"].as_str(), Some("1979-05-27"));
    assert_eq!(doc["nodes"].as_array().unwrap().len(), 2);
    let numbers = doc["numbers"].as_array().unwrap();
    assert_eq!(numbers[0].as_integer(), Some(0));
    assert_eq!(
        numbers[1].as_float().unwrap().to_bits(),
        (-0.0f64).to_bits()
    );
    assert_eq!(numbers[2].as_integer(), Some(9_007_199_254_740_991));
    assert_eq!(numbers[3].as_float(), Some(9_007_199_254_740_992.0));
    assert_eq!(numbers[4].as_float(), Some(1e100));
    assert_eq!(numbers[5].as_float(), Some(f64::INFINITY));
    assert_eq!(numbers[6].as_float(), Some(f64::NEG_INFINITY));
    assert!(numbers[7].as_float().unwrap().is_nan());
    assert!(numbers[8].as_float().unwrap().is_nan());
    let encoded_numbers = text
        .lines()
        .find(|line| line.starts_with("numbers = "))
        .unwrap();
    assert!(
        encoded_numbers.ends_with(",inf,-inf,nan,nan]"),
        "{encoded_numbers}"
    );
    Ok(())
}

#[test]
fn encoder_rejects_invalid_shapes_and_stays_usable_after_errors() -> mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("api.luau");
    fs::write(&entry, "return require('@fino/toml')")?;
    let lua = Lua::new();
    let api = fino::load_module(&lua, &entry)?;
    let encode: Function = api.raw_get("encode")?;
    for (source, message) in [
        ("local x = {}; x.self = x; return x", "cyclic"),
        ("return {v = {[2] = 0}}", "dense array"),
        ("return {v = {1, mixed = true}}", "dense array"),
        ("return {1}", "document"),
        ("return {callback = function() end}", "function"),
        (
            "local x = {}; local t = x; for _ = 1,65 do t.v = {}; t = t.v end; return x",
            "64 levels",
        ),
        ("return {bytes = string.rep('a', 4 * 1024 * 1024)}", "4 MiB"),
    ] {
        let table: Table = lua.load(source).eval()?;
        let err = encode.call::<String>(table).unwrap_err().to_string();
        assert!(err.contains(message), "{err}");
    }
    for (source, expected) in [
        (
            "return {a = {1, b = 2}}",
            r#"toml.encode: $["a"]: expected a dense array without extra fields"#,
        ),
        (
            r#"return {a = "private\xffvalue"}"#,
            r#"toml.encode: $["a"]: string value must be valid UTF-8"#,
        ),
        (
            r#"return {nested = {{["a\nb"] = "\xff"}}}"#,
            r#"toml.encode: $["nested"][1]["a\nb"]: string value must be valid UTF-8"#,
        ),
        (
            r#"return {a = {["private\xffkey"] = 1}}"#,
            r#"toml.encode: $["a"]: table key must be valid UTF-8"#,
        ),
        (
            r#"return {[string.rep("a", 32) .. "unprinted"] = "\xff"}"#,
            r#"toml.encode: $["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa…"]: string value must be valid UTF-8"#,
        ),
    ] {
        let table: Table = lua.load(source).eval()?;
        let error = encode.call::<String>(table).unwrap_err();
        assert!(
            error.chain().any(|cause| matches!(
                cause.downcast_ref::<mlua::Error>(),
                Some(mlua::Error::RuntimeError(message)) if message == expected
            )),
            "expected {expected:?}, got {error}"
        );
    }
    // The byte budget wins before UTF-8 validation or TOML formatting.
    let oversized = lua.create_string(vec![0xff; 4 * 1024 * 1024 + 1])?;
    let long_key = lua.create_table_from([(oversized.clone(), true)])?;
    let long_value = lua.create_table_from([("value", oversized)])?;
    for table in [long_key, long_value] {
        let error = encode.call::<String>(table).unwrap_err().to_string();
        assert!(error.contains("4 MiB"), "{error}");
    }
    let date: Function = api.raw_get("datetime")?;
    for bad in ["1979-02-30", "1979-05-27\nx = 1", "3.5"] {
        assert!(date.call::<mlua::Value>(bad).is_err());
    }
    let empty: Table = api.raw_get::<Function>("array")?.call(())?;
    assert!(encode.call::<String>(empty).is_err());
    assert_eq!(encode.call::<String>(lua.create_table()?)?, "");
    Ok(())
}
