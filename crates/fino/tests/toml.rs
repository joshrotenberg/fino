use std::{fs, path::Path, process::Command};

use fino::{
    Entry,
    mlua::{self, Function, Lua, Table},
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/runtime-compat/fino-toml.luau"
);
const RESULT: &str = "nested tables and arrays, located error, string dates, rejected integer";

#[test]
fn cli_checks_and_runs_the_strict_fixture() -> std::io::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let checked = Command::new(cli).args(["check", FIXTURE]).output()?;
    assert!(
        checked.status.success() && checked.stderr.is_empty(),
        "{checked:?}"
    );
    let run = Command::new(cli).arg(FIXTURE).output()?;
    assert!(run.status.success() && run.stderr.is_empty(), "{run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim_end(), RESULT);
    Ok(())
}

#[test]
fn caller_owned_vm_checks_and_runs_the_same_fixture() -> mlua::Result<()> {
    let path = Path::new(FIXTURE);
    fino::check_file(path).map_err(mlua::Error::runtime)?;
    let lua = Lua::new();
    let Entry::Script(entry) = fino::load_entry(&lua, path)? else {
        panic!("expected a script")
    };
    assert_eq!(entry.call::<String>(())?, RESULT);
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
        ("n = 1e999", "line 1, column 5: float is out of range"),
        ("n = 1\nn = 2", "line 2, column 1"),
    ] {
        let error = decode.call::<Table>(source).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
    }
    for (input, message) in [
        (lua.create_string([0xff])?, "valid UTF-8"),
        (
            lua.create_string(vec![b' '; 16 * 1024 * 1024 + 1])?,
            "exceeds 16 MiB",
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
