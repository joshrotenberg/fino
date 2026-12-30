use std::{fs, path::Path, process::Command};

use fino::{
    Entry,
    mlua::{self, Function, Lua, Table, Value},
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/runtime-compat/fino-regex.luau"
);
const RESULT: &str = "first Unicode match, byte offsets, empty match, miss and invalid pattern";

#[test]
fn strict_workload_runs_in_the_cli_and_an_embedded_vm() -> mlua::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let check = Command::new(cli).args(["check", FIXTURE]).output()?;
    assert!(
        check.status.success() && check.stderr.is_empty(),
        "{check:?}"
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
fn checker_exposes_an_optional_typed_match() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("types.luau");
    let prefix = "--!strict\nlocal regex = require('@fino/regex')\n";
    fs::write(
        &path,
        format!(
            "{prefix}local m: regex.Match? = regex.find('x', 'x')\nif m then return string.sub(m.text, m.start, m.finish) end\nreturn ''"
        ),
    )?;
    fino::check_file(&path).unwrap();
    for bad in [
        "regex.find(12, 'x')",
        "regex.find('x', false)",
        "local m: regex.Match = regex.find('x', 'y')",
        "assert(regex.find('x', 'x')).start = 1",
    ] {
        fs::write(&path, format!("{prefix}{bad}"))?;
        let err = fino::check_file(&path).unwrap_err();
        assert!(err.contains("TypeError") && err.contains(bad), "{err}");
    }
    Ok(())
}

#[test]
fn enforces_resource_and_string_limits() -> mlua::Result<()> {
    let lua = Lua::new();
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("module.luau");
    fs::write(&path, "return require('@fino/regex')")?;
    let module = fino::load_module(&lua, &path)?;
    let find: Function = module.raw_get("find")?;

    // A comment makes the source exactly 4 KiB with a small compiled expression.
    let pattern = format!("(?x)x#{}", "a".repeat(4096 - 6));
    let text = format!("{}x", "a".repeat(1024 * 1024 - 1));
    let m: Table = find.call((pattern.as_str(), text.as_str()))?;
    assert_eq!(m.raw_get::<usize>("start")?, text.len());
    assert_eq!(m.raw_get::<usize>("finish")?, text.len());
    assert_eq!(m.raw_get::<String>("text")?, "x");
    assert!(m.is_readonly() && module.is_readonly());

    let bad = Value::String(lua.create_string([0xff])?);
    let valid = Value::String(lua.create_string("a")?);
    for (args, why) in [
        (
            (
                Value::String(lua.create_string(format!("{pattern}a"))?),
                valid.clone(),
            ),
            "pattern exceeds 4 KiB",
        ),
        (
            (
                valid.clone(),
                Value::String(lua.create_string(format!("{text}a"))?),
            ),
            "text exceeds 1 MiB",
        ),
        (
            (
                Value::String(lua.create_string("a{1000000}")?),
                valid.clone(),
            ),
            "size limit",
        ),
        ((bad.clone(), valid.clone()), "pattern must be valid UTF-8"),
        ((valid.clone(), bad), "text must be valid UTF-8"),
        (
            (Value::Boolean(false), valid),
            "expects a pattern string and a text string",
        ),
    ] {
        let error = find.call::<Value>(args).unwrap_err().to_string();
        assert!(
            error.contains("regex.find") && error.contains(why),
            "{error}"
        );
    }

    for (length, limit) in [
        (0, 4194304),
        (256 * 1024, 4194304),
        (512 * 1024, 2097152),
        (text.len(), 1048576),
    ] {
        let error = find
            .call::<Value>((r"(\w{64}){64}", &text[..length]))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(&format!("size limit of {limit} bytes"))
                && error.contains("[A-Za-z0-9_]"),
            "{error}"
        );
    }
    for (pattern, diagnostic) in [
        ("a{2,", "unclosed counted repetition"),
        ("a{4,2}", "invalid repetition count range"),
        ("a{4294967296}", "decimal literal invalid"),
    ] {
        let error = find
            .call::<Value>((pattern, "aaaa"))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(diagnostic) && !error.contains("[A-Za-z0-9_]"),
            "{error}"
        );
    }
    let empty: Table = find.call(("", ""))?;
    assert_eq!(
        (
            empty.raw_get::<i32>("start")?,
            empty.raw_get::<i32>("finish")?
        ),
        (1, 0)
    );
    Ok(())
}
