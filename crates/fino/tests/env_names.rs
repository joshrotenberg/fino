use std::{fs, io, process::Command};

use fino::{
    InlineLanguage, InterruptHandle, environment, load_inline,
    mlua::{self, Lua, Value},
    standard_context,
};

const FINO: &str = env!("CARGO_BIN_EXE_fino");
const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/env-names.luau");

fn fino() -> Command {
    let mut command = Command::new(FINO);
    command.env_clear();
    command
}

#[test]
fn cli_lists_sorted_names_with_no_values() -> io::Result<()> {
    let mut command = fino();
    command
        .args([EXAMPLE, "FINO_TEST_"])
        .env("FINO_TEST_É", "fake-accented")
        .env("FINO_TEST_ALPHA", "fake-alpha");
    #[cfg(unix)]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        command.env("FINO_TEST_ZULU", OsStr::from_bytes(&[0xff]));
    }
    #[cfg(not(unix))]
    command.env("FINO_TEST_ZULU", "fake-zulu");
    #[cfg(windows)]
    command.env("=C:", r"C:\fino-synthetic");

    let output = command.output()?;
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(
        std::str::from_utf8(&output.stdout)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["FINO_TEST_ALPHA", "FINO_TEST_ZULU", "FINO_TEST_É"]
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn cli_refuses_the_entire_list_when_a_name_is_not_utf8() -> io::Result<()> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let output = fino()
        .args([EXAMPLE, "FINO_TEST_"])
        .env("FINO_TEST_ALPHA", "fake-alpha")
        .env(OsStr::from_bytes(b"FINO_TEST_BAD_\xff"), "fake-bad-value")
        .output()?;
    assert!(!output.status.success() && output.stdout.is_empty());
    let error = std::str::from_utf8(&output.stderr).unwrap();
    assert!(
        error.contains("env.names: environment contains a non-UTF-8 name"),
        "{error}"
    );
    assert!(!error.contains("FINO_TEST_BAD") && !error.contains("fake-bad-value"));
    Ok(())
}

#[test]
fn a_lookup_only_context_in_the_cli_cannot_list_ambient_names() -> io::Result<()> {
    let output = fino()
        .env("FINO_TEST_AMBIENT", "fake-ambient")
        .args([
            "-e",
            r#"
local env = require("@fino/env")
local lookupOnly = {env = {get = function() return nil end}}
local ok, failure = pcall(env.names, lookupOnly)
assert(not ok and string.find(tostring(failure), "host does not provide environment name enumeration", 1, true))
"#,
        ])
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    Ok(())
}

#[test]
fn embedded_hosts_opt_in_to_a_scoped_list_without_mutating_it() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    let run = load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local ctx = ...
local env = require("@fino/env")
return table.concat(env.names(ctx), ","), env.get(ctx, "FINO_TEST_ALPHA")
"#,
    )?;
    let denied = run.call::<Value>(ctx.clone()).unwrap_err().to_string();
    assert!(
        denied.contains("this host does not provide 'env'"),
        "{denied}"
    );

    let granted = environment(&lua, |name| {
        (name == "FINO_TEST_ALPHA").then(|| "scoped-fake-value".into())
    })?;
    ctx.raw_set("env", granted.clone())?;
    let denied = run.call::<Value>(ctx.clone()).unwrap_err().to_string();
    assert!(
        denied.contains("host does not provide environment name enumeration"),
        "{denied}"
    );

    let supplied = lua.create_sequence_from(["FINO_TEST_ZULU", "FINO_TEST_ALPHA"])?;
    let list = supplied.clone();
    granted.raw_set("names", lua.create_function(move |_, ()| Ok(list.clone()))?)?;
    let (names, value): (String, String) = run.call(ctx.clone())?;
    assert_eq!(names, "FINO_TEST_ALPHA,FINO_TEST_ZULU");
    assert_eq!(value, "scoped-fake-value");
    assert_eq!(supplied.raw_get::<String>(1)?, "FINO_TEST_ZULU");

    granted.raw_set("names", lua.create_function(|lua, ()| lua.create_table())?)?;
    let (names, _): (String, String) = run.call(ctx.clone())?;
    assert!(names.is_empty());

    granted.raw_set(
        "names",
        lua.create_function(|lua, ()| {
            let malformed = lua.create_sequence_from(["FINO_TEST_ALPHA"])?;
            malformed.raw_set(3, "FINO_TEST_ZULU")?;
            Ok(malformed)
        })?,
    )?;
    let refused = run.call::<Value>(ctx.clone()).unwrap_err().to_string();
    assert!(refused.contains("dense sequence of names"), "{refused}");

    granted.raw_set(
        "names",
        lua.create_function(|lua, ()| lua.create_sequence_from(["FINO_TEST_BAD=fake-value"]))?,
    )?;
    let refused = run.call::<Value>(ctx).unwrap_err().to_string();
    assert!(refused.contains("invalid lookup name"), "{refused}");
    assert!(!refused.contains("FINO_TEST_BAD") && !refused.contains("fake-value"));
    Ok(())
}

#[test]
fn checker_supports_lookup_only_contexts_and_types_the_name_list() -> io::Result<()> {
    let checked = fino().args(["check", EXAMPLE]).output()?;
    assert!(checked.status.success(), "{checked:?}");
    let dir = tempfile::tempdir()?;
    let fixture = dir.path().join("names-check.luau");
    let source = r#"--!strict
local env = require("@fino/env")
local types = require("@fino/env-types")
local lookup: types.Context = {env = {get = function(_name: string): string? return nil end}}
local value: string? = env.get(lookup, "FINO_TEST_ALPHA")
local names: {string} = env.names(lookup)
return value, names
"#;
    fs::write(&fixture, source)?;
    let accepted = fino().arg("check").arg(&fixture).output()?;
    assert!(accepted.status.success(), "{accepted:?}");

    fs::write(
        &fixture,
        source.replace("{string} = env.names", "{number} = env.names"),
    )?;
    let rejected = fino().arg("check").arg(&fixture).output()?;
    assert!(!rejected.status.success());
    let error = std::str::from_utf8(&rejected.stderr).unwrap();
    assert!(
        error.contains("env.names(lookup)") && error.contains("TypeError"),
        "{error}"
    );
    Ok(())
}
