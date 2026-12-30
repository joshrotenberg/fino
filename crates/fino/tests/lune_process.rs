use std::{cell::Cell, fs, path::Path, rc::Rc};

use fino::{Entry, Namespaces, mlua};
use mlua::{Lua, LuaString, Table};

const GRANT: &str = "@lune/process requires a process grant";
const SCRIPT: &str = r#"--!strict
-- fino: script
local process = require("@lune/process")
local result: process.ExecResult = process.exec("virtual-tool", {"two words", ""}, {
    cwd = "virtual-dir",
    env = {OVERLAY = "value"},
    stdio = {stdin = buffer.fromstring(string.char(0, 255, 10)), stdout = "default"},
})
assert(not result.ok and result.code == 7)
assert(result.stdout == string.char(0, 255, 10) and result.stderr == "separate")
return result
"#;

fn entry(lua: &Lua, path: &Path) -> mlua::Result<mlua::Function> {
    let Entry::Script(entry) = fino::load_entry(lua, path)? else {
        panic!("expected a script");
    };
    Ok(entry)
}

#[test]
fn checker_and_vm_require_the_grant_and_use_the_supplied_run_function() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("compat.luau");
    fs::write(&script, SCRIPT)?;
    let profile = Namespaces::default().with_lune_process();
    assert!(fino::check_file(&script).unwrap_err().contains(GRANT));
    fino::check_file_with_namespaces(&script, profile).unwrap();

    let denied = Lua::new();
    let error = entry(&denied, &script)?.call::<Table>(()).unwrap_err();
    assert!(error.to_string().contains(GRANT), "{error}");

    let lua = Lua::new();
    let calls = Rc::new(Cell::new(0));
    let recording = calls.clone();
    let provider = lua.create_table()?;
    assert!(fino::install_lune_process(&lua, &provider).is_err());
    provider.raw_set(
        "run",
        lua.create_function(move |lua, (argv, options): (Table, Table)| {
            recording.set(recording.get() + 1);
            assert_eq!(
                argv.sequence_values::<String>()
                    .collect::<mlua::Result<Vec<_>>>()?,
                ["virtual-tool", "two words", ""]
            );
            assert_eq!(options.raw_get::<String>("cwd")?, "virtual-dir");
            assert_eq!(
                options
                    .raw_get::<Table>("env")?
                    .raw_get::<String>("OVERLAY")?,
                "value"
            );
            assert_eq!(options.raw_get::<String>("stdout")?, "capture");
            assert_eq!(options.raw_get::<String>("stderr")?, "capture");
            let bytes: LuaString = options.raw_get("input")?;
            assert_eq!(bytes.as_bytes().as_ref(), [0, 255, 10]);
            let result = lua.create_table()?;
            result.raw_set("success", false)?;
            result.raw_set("status", 7)?;
            result.raw_set("stdout", bytes)?;
            result.raw_set("stderr", "separate")?;
            Ok(result)
        })?,
    )?;
    let wrong_vm = fino::install_lune_process(&denied, &provider).unwrap_err();
    assert!(
        wrong_vm.to_string().contains("different Lua VM"),
        "{wrong_vm}"
    );
    fino::install_lune_process(&lua, &provider)?;
    assert!(fino::install_lune_process(&lua, &provider).is_err());
    entry(&lua, &script)?.call::<Table>(())?;
    assert_eq!(calls.get(), 1);

    fs::write(
        &script,
        SCRIPT.replace("stdout = \"default\"", "stdout = \"forward\""),
    )?;
    let diagnostic = fino::check_file_with_namespaces(&script, profile).unwrap_err();
    assert!(
        diagnostic.contains("TypeError") && diagnostic.contains("forward"),
        "{diagnostic}"
    );
    let rejected = entry(&lua, &script)?.call::<Table>(()).unwrap_err();
    assert!(
        rejected
            .to_string()
            .contains("only support default capture"),
        "{rejected}"
    );
    assert_eq!(calls.get(), 1);

    for (arguments, expected) in [
        (
            r#""virtual-tool", {[1] = "arg", [3] = "gap"}"#,
            "dense string sequence",
        ),
        (r#""virtual-tool", nil, {shell = false}"#, "shell option"),
        (
            r#""virtual-tool", nil, {stdio = "inherit"}"#,
            "default capture",
        ),
        (
            r#""virtual-tool", nil, {stdio = {stdin = 42}}"#,
            "string or buffer",
        ),
        (
            r#""virtual-tool", nil, {env = {OVERLAY = false}}"#,
            "string-to-string",
        ),
        (
            r#""virtual-tool", nil, {stdio = {extra = true}}"#,
            "unknown stdio option",
        ),
        (
            r#""virtual-tool", nil, {[1] = "extra"}"#,
            "option keys must be strings",
        ),
        ("''", "program must be nonempty"),
    ] {
        fs::write(
            &script,
            format!("-- fino: script\nreturn require(\"@lune/process\").exec({arguments})\n"),
        )?;
        let error = entry(&lua, &script)?.call::<Table>(()).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
    assert_eq!(calls.get(), 1);
    Ok(())
}

#[test]
fn source_and_bytecode_bundles_require_the_target_vm_grant() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("compat.luau");
    fs::write(&script, SCRIPT)?;
    assert!(
        fino::bundle::build(&script, false)
            .err()
            .unwrap()
            .contains(GRANT)
    );
    for bytecode in [false, true] {
        let bundle = fino::bundle::build_with_namespaces(
            &script,
            bytecode,
            Namespaces::default().with_lune_process(),
        )
        .unwrap();
        let lua = Lua::new();
        // SAFETY: the bundle was built locally just above.
        let error = unsafe { fino::bundle::load_entry(&lua, &bundle.payload) }
            .err()
            .unwrap();
        assert!(error.to_string().contains(GRANT), "{error}");
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn cli_checks_and_runs_the_captured_namespace() -> mlua::Result<()> {
    use std::process::Command;

    let temp = tempfile::tempdir()?;
    let script = temp.path().join("compat.luau");
    fs::write(
        &script,
        r#"--!strict
-- fino: script
local process = require("@lune/process")
local function expect(command: string, ok: boolean, code: number, stdout: string, stderr: string)
    local result = process.exec("/bin/sh", {"-c", command})
    assert(result.ok == ok and result.code == code, command)
    assert(result.stdout == stdout and result.stderr == stderr, command)
end

expect("printf out; printf err >&2; exit 7", false, 7, "out", "err")
expect("printf out; printf err >&2; exit 0", true, 0, "out", "err")
expect("kill -TERM $$", true, 0, "", "")
expect("printf out; kill -TERM $$", true, 0, "out", "")
expect("printf out; printf 'bad\n' >&2; kill -TERM $$", false, 1, "out", "bad\n")
expect("printf '\\377\\000' >&2; kill -TERM $$", false, 1, "", string.char(255, 0))
"#,
    )?;
    let binary = env!("CARGO_BIN_EXE_fino");
    let check = Command::new(binary).arg("check").arg(&script).output()?;
    assert!(check.status.success(), "{check:?}");
    let run = Command::new(binary).arg(&script).output()?;
    assert!(run.status.success(), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.is_empty(), "{run:?}");
    Ok(())
}
