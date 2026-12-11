use std::{fs, io, process::Command};

#[cfg(unix)]
use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

use fino::mlua::{Function, Lua, LuaString, Value};

const SCRIPT: &str = r#"--!strict
local env = require("@fino/env")
local io = require("@fino/io")
local envTypes = require("@fino/env-types")
local ioTypes = require("@fino/io-types")
type Context = envTypes.Context & ioTypes.OutputContext & ioTypes.ErrorContext
return {
    main = function(ctx: Context, argv: {string})
        local name = argv[1]
        local value = env.get(ctx, name)
        io["write-line"](ctx, if value then "value=" .. value else "missing")
        io["write-error-line"](ctx, "finished")
        return value
    end,
}"#;

fn assert_report(command: &mut Command, expected: &[u8]) -> io::Result<()> {
    let output = command.output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, expected);
    assert_eq!(output.stderr, b"finished\n");
    Ok(())
}

#[test]
fn checker_and_cli_resolve_the_shipped_environment_and_io_modules() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("entry.luau"), SCRIPT)?;
    let fino = env!("CARGO_BIN_EXE_fino");
    let checked = Command::new(fino)
        .current_dir(dir.path())
        .args(["check", "entry.luau"])
        .output()?;
    assert!(checked.status.success(), "{checked:?}");
    for (value, expected) in [
        (Some("demo"), &b"value=demo\n"[..]),
        (Some(""), &b"value=\n"[..]),
        (None, &b"missing\n"[..]),
    ] {
        let mut command = Command::new(fino);
        command
            .current_dir(dir.path())
            .args(["entry.luau", "FINO_TEST_ENV"]);
        match value {
            Some(value) => command.env("FINO_TEST_ENV", value),
            None => command.env_remove("FINO_TEST_ENV"),
        };
        assert_report(&mut command, expected)?;
    }

    assert_report(
        Command::new(fino)
            .current_dir(dir.path())
            .args(["entry.luau", "FINO_CAFÉ"])
            .env("FINO_CAFÉ", "雪"),
        "value=雪\n".as_bytes(),
    )?;
    #[cfg(unix)]
    assert_report(
        Command::new(fino)
            .current_dir(dir.path())
            .args(["entry.luau", "FINO_TEST_ENV"])
            .env("FINO_TEST_ENV", OsStr::from_bytes(&[0xff])),
        b"value=\xff\n",
    )?;

    fs::write(
        dir.path().join("entry.luau"),
        SCRIPT.replace("env.get(ctx, name)", "env.get(ctx, 42)"),
    )?;
    let rejected = Command::new(fino)
        .current_dir(dir.path())
        .args(["check", "entry.luau"])
        .output()?;
    assert!(!rejected.status.success(), "{rejected:?}");
    let diagnostic = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        diagnostic.contains("env.get(ctx, 42)") && diagnostic.contains("number"),
        "{diagnostic}"
    );
    Ok(())
}

#[test]
fn embedded_environment_and_outputs_are_injected_separately() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, fino::InterruptHandle::default())?;
    for key in ["env", "io"] {
        assert!(ctx.raw_get::<Value>(key)?.is_nil());
    }
    let env = fino::environment(&lua, |name| match name {
        "DEMO" => Some("memory".into()),
        "EMPTY" => Some("".into()),
        #[cfg(unix)]
        "BYTES" => {
            use std::os::unix::ffi::OsStringExt;
            Some(std::ffi::OsString::from_vec(vec![0xff]))
        }
        "42" | "" | "a=b" | "a\0b" => panic!("invalid name reached the provider"),
        _ => None,
    })?;
    let lookup: Function = env.raw_get("get")?;
    for value in [
        Value::Integer(42),
        Value::String(lua.create_string([0xff])?),
        Value::String(lua.create_string("")?),
        Value::String(lua.create_string("a=b")?),
        Value::String(lua.create_string("a\0b")?),
    ] {
        assert!(lookup.call::<Value>(value).is_err());
    }
    #[cfg(unix)]
    assert_eq!(
        lookup.call::<LuaString>("BYTES")?.as_bytes().as_ref(),
        &[0xff]
    );
    ctx.raw_set("env", env)?;

    let output = lua.create_table()?;
    for (operation, rendered) in [
        ("write-line", "value=memory"),
        ("write-error-line", "finished"),
    ] {
        output.raw_set(
            operation,
            lua.create_function(move |_, value: LuaString| {
                assert_eq!(value.as_bytes().as_ref(), rendered.as_bytes());
                Ok(())
            })?,
        )?;
    }
    assert!(
        fino::standard_output(&lua)?
            .raw_get::<Value>("write-error-line")?
            .is_nil()
    );
    ctx.raw_set("io", output)?;
    let main: Function = fino::load_module(&lua, &entry)?.raw_get("main")?;
    let result: String = main.call((ctx, lua.create_sequence_from(["DEMO"])?))?;
    assert_eq!(result, "memory");
    Ok(())
}

#[cfg(unix)]
#[test]
fn an_unavailable_stderr_does_not_panic_the_runner() -> std::io::Result<()> {
    use std::{os::fd::OwnedFd, os::unix::net::UnixStream, process::Stdio};

    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let (reader, writer) = UnixStream::pair()?;
    drop(reader);
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(entry)
        .arg("FINO_TEST_ENV")
        .env_remove("FINO_TEST_ENV")
        .stderr(Stdio::from(OwnedFd::from(writer)))
        .output()?;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(output.stdout, b"missing\n");
    Ok(())
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn relocated_bundles_resolve_environment_at_launch() -> std::io::Result<()> {
    use std::env::consts::EXE_SUFFIX;

    let build = tempfile::tempdir()?;
    let install = tempfile::tempdir()?;
    let runner = build.path().join(format!("fino{EXE_SUFFIX}"));
    fs::copy(env!("CARGO_BIN_EXE_fino"), &runner)?;
    fs::write(build.path().join("entry.luau"), SCRIPT)?;
    let mut apps = Vec::new();
    for (name, flags) in [("source", &[][..]), ("bytecode", &["--bytecode"][..])] {
        let name = format!("{name}{EXE_SUFFIX}");
        let output = Command::new(&runner)
            .current_dir(build.path())
            .env("PATH", "")
            .env("FINO_CAFÉ", "build")
            .arg("build")
            .args(flags)
            .args(["entry.luau", "-o", &name])
            .output()?;
        assert!(output.status.success(), "{output:?}");
        let app = install.path().join(&name);
        fs::rename(build.path().join(&name), &app)?;
        apps.push(app);
    }
    build.close()?;
    for app in apps {
        let mut command = Command::new(app);
        command
            .current_dir(install.path())
            .env("PATH", "")
            .arg("FINO_CAFÉ");
        assert_report(command.env("FINO_CAFÉ", "雪"), "value=雪\n".as_bytes())?;
        #[cfg(unix)]
        assert_report(
            command.env("FINO_CAFÉ", OsStr::from_bytes(&[0xff])),
            b"value=\xff\n",
        )?;
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn print_keeps_its_order_with_io_writes_and_children_on_a_pipe() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(
        dir.path().join("order.luau"),
        r#"-- fino: script
local io = require("@fino/io")
local process = require("@fino/process")
local ctx = ...
print("1 print")
io["write-line"](ctx, "2 write-line")
print("3", "print")
io.write(ctx, "4 write\n")
process.run(ctx, {"/bin/sh", "-c", "echo 5 child"}, {stdout = "inherit"})
print("6 print")
"#,
    )?;
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir.path())
        .arg("order.luau")
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "1 print\n2 write-line\n3\tprint\n4 write\n5 child\n6 print\n"
    );
    Ok(())
}
