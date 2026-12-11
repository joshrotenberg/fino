use std::{fs, path::Path, process::Command};

use fino::{
    Entry, InterruptHandle, Interrupted,
    mlua::{self, Function, Lua, Value},
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/runtime-compat/fino-hash.luau"
);
const RESULT: &str = "SHA-256 empty, ASCII, binary and block-boundary vectors";

#[test]
fn strict_checksum_fixture_runs_in_cli_and_caller_owned_vm() -> mlua::Result<()> {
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
        panic!("expected a script")
    };
    assert_eq!(script.call::<String>(())?, RESULT);
    Ok(())
}

#[test]
fn enforces_the_byte_limit_and_preserves_typed_interruption() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("module.luau");
    fs::write(&path, "return require('@fino/hash')")?;
    let lua = Lua::new();
    let module = fino::load_module(&lua, &path)?;
    assert!(module.is_readonly());
    let sha256: Function = module.raw_get("sha256")?;
    let limit = 16 * 1024 * 1024;
    assert_eq!(
        sha256.call::<String>(lua.create_string(vec![0xff; limit])?)?,
        "dffab0dd410657cb30c7b2fd7f2586a4792e8472e58882b3532581f8111a646d"
    );
    for (input, message) in [
        (
            Value::String(lua.create_string(vec![0; limit + 1])?),
            "hash.sha256: input exceeds 16 MiB",
        ),
        (Value::Integer(42), "hash.sha256 expects a byte string"),
    ] {
        let err = sha256.call::<Value>(input).unwrap_err();
        assert!(err.to_string().contains(message), "{err}");
    }
    let interrupt = InterruptHandle::default();
    let err = interrupt
        .run(|| {
            assert!(interrupt.request());
            let error = sha256.call::<Value>(false).unwrap_err();
            assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
            Ok(())
        })
        .unwrap_err();
    assert!(err.downcast_ref::<Interrupted>().is_some(), "{err}");
    assert_eq!(
        sha256.call::<String>("abc")?,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    Ok(())
}

#[test]
fn checker_exposes_a_read_only_string_to_string_function() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("types.luau");
    let prefix = "--!strict\nlocal hash = require('@fino/hash')\n";
    fs::write(
        &path,
        format!("{prefix}local s: string = hash.sha256('hello')\nreturn s"),
    )?;
    fino::check_file(&path).unwrap();
    for bad in [
        "hash.sha256(42)",
        "hash.sha256(buffer.create(1))",
        "local n: number = hash.sha256('')",
        "hash.sha256 = hash.sha256",
    ] {
        fs::write(&path, format!("{prefix}{bad}"))?;
        let err = fino::check_file(&path).unwrap_err();
        assert!(err.contains("TypeError") && err.contains(bad), "{err}");
    }
    Ok(())
}
