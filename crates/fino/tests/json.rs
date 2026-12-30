use std::{fs, io, path::Path, process::Command};

use fino::mlua::{Function, Lua, Table, Value};

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[path = "support/relocation.rs"]
mod relocation;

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

const SCRIPT: &str = r#"--!strict
local json = require("@fino/json")
return {
    json = json,
    main = function()
        print(json.encode(json.array()))
        print(json.encode(json.decode("{}")))
        print(json.encode(json.decode("[null,{},[],false]")))
    end,
}
"#;

const STDOUT: &[u8] = b"[]\n{}\n[null,{},[],false]\n";

fn app(dir: &Path, args: &[&str]) -> io::Result<std::process::Output> {
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir)
        .args(args)
        .output()
}

#[test]
fn the_checker_and_cli_resolve_json() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let checked = app(dir.path(), &["check", "entry.luau"])?;
    assert!(checked.status.success(), "{checked:?}");
    assert!(checked.stderr.is_empty(), "{checked:?}");
    let output = app(dir.path(), &["entry.luau"])?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(lf(&output.stdout), STDOUT);

    fs::write(
        &entry,
        SCRIPT.replace(r#"json.decode("{}")"#, "json.decode(12)"),
    )?;
    let rejected = app(dir.path(), &["check", "entry.luau"])?;
    assert!(!rejected.status.success(), "{rejected:?}");
    let diagnostic = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        diagnostic.contains("json.decode(12)") && diagnostic.contains("string"),
        "{diagnostic}"
    );
    Ok(())
}

#[test]
fn an_embedded_vm_round_trips_json_shapes_without_host_setup() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let exports = fino::load_module(&lua, &entry)?;
    let json: Table = exports.raw_get("json")?;
    let encode: Function = json.raw_get("encode")?;
    let decode: Function = json.raw_get("decode")?;
    let array: Function = json.raw_get("array")?;
    let null: Value = json.raw_get("null")?;
    assert!(null.is_null());
    assert_ne!(null, Value::Nil);

    for source in [
        "{}",
        "[]",
        "[null,{},[],false]",
        "null",
        "false",
        r#""hé\u0000雪""#,
        "9007199254740991",
        "-9007199254740991",
    ] {
        let decoded: Value = decode.call(source)?;
        let encoded: String = encode.call(decoded)?;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&encoded).unwrap(),
            serde_json::from_str::<serde_json::Value>(source).unwrap(),
        );
    }

    // Converting the significand to f64 before applying the exponent would
    // round this to 9007199254740992 and incorrectly reject it.
    let rounded: Value = decode.call("90071992547409912e-1")?;
    assert_eq!(encode.call::<String>(rounded)?, "9007199254740991");

    let empty: Table = decode.call("[]")?;
    assert!(empty.metatable().is_none());
    empty.raw_set(1, null.clone())?;
    assert_eq!(encode.call::<String>(&empty)?, "[null]");
    empty.raw_set(1, Value::Nil)?;
    assert_eq!(encode.call::<String>(&empty)?, "[]");

    let original = lua.create_table()?;
    let row = lua.create_table_from([("name", "tea")])?;
    original.raw_set(1, &row)?;
    let copy: Table = array.call(&original)?;
    assert_ne!(copy, original);
    assert_eq!(copy.raw_get::<Table>(1)?, row);
    copy.raw_set(1, Value::Nil)?;
    assert_eq!(original.raw_len(), 1);
    assert_eq!(encode.call::<String>(copy)?, "[]");

    let object: Table = decode.call(r#"{"value":0,"value":null}"#)?;
    assert_eq!(object.raw_get::<Value>("value")?, null);
    assert_eq!(encode.call::<String>(object)?, r#"{"value":null}"#);
    Ok(())
}

#[test]
fn malformed_or_unsupported_values_are_reported() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let json: Table = fino::load_module(&lua, &entry)?.raw_get("json")?;
    let encode: Function = json.raw_get("encode")?;
    let decode: Function = json.raw_get("decode")?;
    let array: Function = json.raw_get("array")?;

    let message = "number with no fractional part is outside the safe JSON integer range";
    let decode_error = format!("json.decode: {message}");
    let encode_error = format!("json.encode: {message}");
    for source in ["9007199254740992", "-9007199254740992", "1e300"] {
        let error = decode.call::<Value>(source).unwrap_err().to_string();
        assert!(error.contains(&decode_error), "{source}: {error}");

        let number = Value::Number(source.parse().unwrap());
        let error = encode.call::<String>(number).unwrap_err().to_string();
        assert!(error.contains(&encode_error), "{source}: {error}");
    }

    for invalid in ["[] {}", "[1,]", r#""\ud800""#, "1e400"] {
        assert!(decode.call::<Value>(invalid).is_err(), "{invalid}");
    }
    assert!(decode.call::<Value>(lua.create_string([0xff])?).is_err());
    for invalid in [
        Value::Nil,
        Value::Number(f64::NAN),
        Value::Number(f64::INFINITY),
        Value::Function(lua.create_function(|_, ()| Ok(()))?),
        Value::String(lua.create_string([0xff])?),
    ] {
        assert!(encode.call::<Value>(invalid).is_err());
    }

    let table = lua.create_table()?;
    table.raw_set(2, "two")?;
    assert!(encode.call::<Value>(&table).is_err(), "hole");
    assert!(array.call::<Value>(&table).is_err(), "hole");
    table.raw_set(1, "one")?;
    table.raw_set("extra", true)?;
    assert!(encode.call::<Value>(&table).is_err(), "mixed keys");

    let marked: Table = array.call(())?;
    marked.raw_set("extra", true)?;
    assert!(
        encode.call::<Value>(&marked).is_err(),
        "marked array with string key"
    );
    let cyclic = lua.create_table()?;
    cyclic.raw_set("self", &cyclic)?;
    let error = encode.call::<Value>(&cyclic).unwrap_err().to_string();
    assert!(error.contains("cyclic table"), "{error}");

    let ordinary: Table = lua
        .load(
            r#"local t = {41}
           return setmetatable(t, {__len = error, __index = error, __iter = error})"#,
        )
        .eval()?;
    assert_eq!(encode.call::<String>(&ordinary)?, "[41]");
    let shared = lua.create_sequence_from([&ordinary, &ordinary])?;
    assert_eq!(encode.call::<String>(shared)?, "[[41],[41]]");

    let text = lua.create_string(vec![b'x'; 2 * 1024 * 1024])?;
    let too_large = lua.create_sequence_from((0..9).map(|_| text.clone()))?;
    let error = encode.call::<Value>(too_large).unwrap_err().to_string();
    assert!(error.contains("16 MiB"), "{error}");
    let deep = format!("{}null{}", "[".repeat(127), "]".repeat(127));
    assert_eq!(
        encode.call::<String>(decode.call::<Value>(deep.as_str())?)?,
        deep
    );
    assert!(decode.call::<Value>(format!("[{deep}]")).is_err());
    Ok(())
}

#[test]
fn json_encode_shape_errors_have_one_runtime_prefix() -> fino::mlua::Result<()> {
    let source = r#"local json = require("@fino/json")
local marked = json.array()
marked[2] = "two"
return json.encode(marked)"#;
    let lua = Lua::new();
    let encode = fino::load_inline(&lua, fino::InlineLanguage::Luau, source)?;
    let (ok, caught, rendered): (bool, Value, String) = lua
        .load("local ok, err = pcall(...); return ok, err, tostring(err)")
        .call(&encode)?;
    assert!(!ok);
    assert!(matches!(caught, Value::Error(_)), "{caught:?}");

    let output = app(Path::new("."), &["-e", source])?;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    for message in [rendered.as_str(), stderr.as_ref()] {
        assert_eq!(
            message.lines().next(),
            Some("runtime error: json.encode: expected a dense array without extra fields"),
            "{message}"
        );
        assert!(message.contains("stack traceback:"), "{message}");
        assert!(message.contains("<eval>.luau:4:"), "{message}");
    }
    Ok(())
}

#[test]
fn embedded_json_preserves_cancellation_before_validating_input() -> fino::mlua::Result<()> {
    use fino::{InterruptHandle, Interrupted};

    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let json: Table = fino::load_module(&lua, &entry)?.raw_get("json")?;
    let interrupt = InterruptHandle::default();
    for (name, invalid) in [
        ("decode", Value::String(lua.create_string([0xff])?)),
        ("decode", Value::Integer(7)),
        ("encode", Value::Table(lua.create_table_from([(2, "two")])?)),
        ("array", Value::Integer(7)),
    ] {
        let function: Function = json.raw_get(name)?;
        let result = interrupt.run(|| {
            assert!(interrupt.request());
            function.call::<Value>(invalid)
        });
        let error = result.unwrap_err();
        assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    }
    Ok(())
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn relocated_bundles_load_json_without_a_companion_module() -> io::Result<()> {
    let build = tempfile::tempdir()?;
    let install = tempfile::tempdir()?;
    let suffix = std::env::consts::EXE_SUFFIX;
    let runner = build.path().join(format!("fino{suffix}"));
    relocation::copy_runner(&runner)?;
    fs::write(build.path().join("entry.luau"), SCRIPT)?;
    let mut apps = Vec::new();
    for (name, options) in [("source", &[][..]), ("bytecode", &["--bytecode"][..])] {
        let name = format!("{name}{suffix}");
        let packed = Command::new(&runner)
            .current_dir(build.path())
            .env("PATH", "")
            .arg("build")
            .args(options)
            .args(["entry.luau", "-o", &name])
            .output()?;
        assert!(packed.status.success(), "{packed:?}");
        let app = install.path().join(&name);
        fs::rename(build.path().join(&name), &app)?;
        apps.push(app);
    }
    build.close()?;
    for app in apps {
        let output = Command::new(app)
            .current_dir(install.path())
            .env("PATH", "")
            .output()?;
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert_eq!(lf(&output.stdout), STDOUT);
    }
    Ok(())
}
