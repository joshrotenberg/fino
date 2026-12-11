use std::{fs, path::Path, process::Command};

use fino::{
    Entry,
    mlua::{self, Function, Lua, LuaString, Value},
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/runtime-compat/fino-base64.luau"
);
const RESULT: &str = "RFC vectors, binary bytes, invalid alphabet and pad bits";

#[test]
fn strict_workload_runs_in_the_cli_and_an_embedded_vm() -> mlua::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let checked = Command::new(cli).args(["check", FIXTURE]).output()?;
    assert!(
        checked.status.success() && checked.stderr.is_empty(),
        "{checked:?}"
    );
    let run = Command::new(cli).arg(FIXTURE).output()?;
    assert!(run.status.success() && run.stderr.is_empty(), "{run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim_end(), RESULT);
    let lua = Lua::new();
    let Entry::Script(script) = fino::load_entry(&lua, Path::new(FIXTURE))? else {
        panic!("expected script")
    };
    assert_eq!(script.call::<String>(())?, RESULT);
    Ok(())
}

#[test]
fn binary_data_round_trips_at_the_size_limit_and_errors_preserve_the_vm() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("module.luau");
    fs::write(&path, "return require('@fino/base64')")?;
    let lua = Lua::new();
    let module = fino::load_module(&lua, &path)?;
    let encode: Function = module.raw_get("encode")?;
    let decode: Function = module.raw_get("decode")?;
    let cap = 3 * 1024 * 1024;
    let raw: Vec<u8> = (0..=255u8).cycle().take(cap).collect();
    let encoded: LuaString = encode.call(lua.create_string(&raw)?)?;
    assert_eq!(encoded.as_bytes().len(), 4 * 1024 * 1024);
    let copy: LuaString = decode.call(encoded)?;
    assert_eq!(copy.as_bytes().as_ref(), raw.as_slice());
    for (function, input, message) in [
        (
            &encode,
            Value::String(lua.create_string(vec![0; cap + 1])?),
            "base64.encode: input exceeds 3 MiB",
        ),
        (
            &decode,
            Value::String(lua.create_string(vec![b'A'; 4 * 1024 * 1024 + 1])?),
            "base64.decode: input exceeds 4 MiB",
        ),
        (
            &decode,
            Value::String(lua.create_string([0xff, 0, 0, 0])?),
            "base64.decode:",
        ),
        (
            &encode,
            Value::Integer(123),
            "base64.encode expects a byte string",
        ),
        (
            &decode,
            Value::Integer(123),
            "base64.decode expects a string",
        ),
    ] {
        let err = function.call::<Value>(input).unwrap_err().to_string();
        assert!(err.contains(message), "{err}");
    }
    assert!(module.is_readonly());
    assert_eq!(decode.call::<String>("b2s=")?, "ok");
    Ok(())
}

#[test]
fn checker_exposes_string_inputs_and_results() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("types.luau");
    let prefix = "--!strict\nlocal base64 = require('@fino/base64')\n";
    fs::write(
        &path,
        format!("{prefix}local s: string = base64.decode(base64.encode('hello'))\nreturn s"),
    )?;
    fino::check_file(&path).unwrap();
    for bad in [
        "base64.encode(42)",
        "base64.decode(buffer.create(1))",
        "local n: number = base64.decode('')",
        "base64.encode = base64.encode",
    ] {
        fs::write(&path, format!("{prefix}{bad}"))?;
        let err = fino::check_file(&path).unwrap_err();
        assert!(err.contains("TypeError") && err.contains(bad), "{err}");
    }
    Ok(())
}
