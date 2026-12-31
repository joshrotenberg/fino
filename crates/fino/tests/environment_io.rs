use std::{fs, io, process::Command};

#[cfg(unix)]
use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

use fino::mlua::{Function, Lua, LuaString, Value};

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[path = "support/relocation.rs"]
mod relocation;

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
        io.write_line(ctx, if value then "value=" .. value else "missing")
        io.write_error_line(ctx, "finished")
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
        ("write_line", "value=memory"),
        ("write_error_line", "finished"),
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
            .raw_get::<Value>("write_error_line")?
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
    relocation::copy_runner(&runner)?;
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

#[test]
fn batch_print_preserves_native_text_mode_bytes() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(
        dir.path().join("lines.luau"),
        r#"print("embedded\nCRLF\r\n", string.char(255, 0))"#,
    )?;
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir.path())
        .arg("lines.luau")
        .output()?;
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    #[cfg(windows)]
    assert_eq!(output.stdout, b"embedded\r\nCRLF\r\r\n\t\xff\0\r\n");
    #[cfg(not(windows))]
    assert_eq!(output.stdout, b"embedded\nCRLF\r\n\t\xff\0\n");
    Ok(())
}

#[cfg(unix)]
#[test]
fn print_keeps_its_order_with_io_writes_and_children_on_a_pipe() -> std::io::Result<()> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use std::{
        io::{Read, Write},
        process::Stdio,
        time::{Duration, Instant},
    };

    const PREFIX: &[u8] = b"1 print\n2 write_line\n3\tnil\tprint\n4 write\n5 child\n6 print\n";
    let dir = tempfile::tempdir()?;
    fs::write(
        dir.path().join("order.luau"),
        r#"-- fino: script
local io = require("@fino/io")
local process = require("@fino/process")
local ctx = ...
print("1 print")
io.write_line(ctx, "2 write_line")
print("3", nil, "print")
io.write(ctx, "4 write\n")
process.run(ctx, {"/bin/sh", "-c", "echo 5 child"}, {stdout = "inherit"})
print("6 print")
assert(io.read_line(ctx) == "continue")
print("7 print")
"#,
    )?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .current_dir(dir.path())
        .arg("order.luau")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let before_release = (|| -> io::Result<_> {
        let stdout = child.stdout.as_mut().unwrap();
        let mut before = vec![0; PREFIX.len()];
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut remaining = before.as_mut_slice();
        while !remaining.is_empty() {
            let wait = deadline.saturating_duration_since(Instant::now());
            let wait = Timespec::try_from(wait).unwrap();
            let mut fds = [PollFd::new(&*stdout, PollFlags::IN)];
            if poll(&mut fds, Some(&wait))? == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "waiting for live stdout",
                ));
            }
            let read = stdout.read(remaining)?;
            if read == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "waiting for live stdout",
                ));
            }
            remaining = &mut remaining[read..];
        }
        child.stdin.take().unwrap().write_all(b"continue\n")?;
        Ok(before)
    })();
    if before_release.is_err() {
        let _ = child.kill();
    }
    let output = child.wait_with_output()?;
    assert_eq!(before_release?, PREFIX);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"7 print\n");
    assert!(output.stderr.is_empty(), "{output:?}");
    Ok(())
}

#[cfg(unix)]
#[test]
fn closed_stdout_only_consumes_batch_print_writes_and_flushes() -> io::Result<()> {
    use std::{path::Path, process::Stdio};

    // A write to a closed stdout that nothing catches ends without a message.
    const QUIET: (i32, &str) = (141, "");
    const CLOSED: &str = r#"-- fino: script
local ctx, argv = ...
local io = require("@fino/io")
if argv[1] == "write" then
    io.write_line(ctx, "explicit output")
elseif argv[1] == "caught-error" then
    local sentinel = {}
    local value = setmetatable({}, {__tostring = function() error(sentinel) end})
    local ok, caught = pcall(print, "first", value)
    assert(not ok and rawequal(caught, sentinel))
else
    local converted = false
    print("first", setmetatable({}, {__tostring = function()
        if argv[1] == "conversion-error" then error("conversion failed") end
        converted = true
        return "later"
    end}))
    assert(converted)
end
ctx.fs.write("tail", "reached")
io.write_error_line(ctx, "tail reached")
"#;
    fn check(
        root: &Path,
        program: impl AsRef<Path>,
        args: &[&str],
        failure: Option<(i32, &str)>,
    ) -> io::Result<()> {
        let tail = root.join("tail");
        let (reader, writer) = io::pipe()?;
        drop(reader);
        let output = Command::new(program.as_ref())
            .current_dir(root)
            .args(args)
            .stdout(Stdio::from(writer))
            .output()?;
        if let Some((status, message)) = failure {
            assert_eq!(output.status.code(), Some(status), "{output:?}");
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(message),
                "{output:?}"
            );
            assert_eq!(output.stderr.is_empty(), message.is_empty(), "{output:?}");
            assert!(!tail.exists(), "{args:?}");
        } else {
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stderr, b"tail reached\n");
            assert_eq!(fs::read(&tail)?, b"reached");
            fs::remove_file(tail)?;
        }
        Ok(())
    }

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let fino = env!("CARGO_BIN_EXE_fino");
    fs::write(root.join("closed.luau"), CLOSED)?;
    fs::write(
        root.join("shebang.luau"),
        CLOSED.replacen("-- fino: script", "#!/usr/bin/env fino", 1),
    )?;
    fs::write(
        root.join("fino.toml"),
        "version=1\n[tasks.closed]\nfile='closed.luau'\n",
    )?;
    check(root, fino, &["closed.luau"], None)?;
    check(root, fino, &["tasks", "run", "closed"], None)?;
    check(root, fino, &["closed.luau", "caught-error"], None)?;
    check(root, fino, &["-i", "closed.luau"], Some(QUIET))?;
    check(root, fino, &["-e", CLOSED], Some(QUIET))?;
    check(root, fino, &["shebang.luau"], Some(QUIET))?;
    check(root, fino, &["closed.luau", "write"], Some(QUIET))?;
    check(
        root,
        fino,
        &["closed.luau", "conversion-error"],
        Some((1, "conversion failed")),
    )?;

    #[cfg(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "linux", target_pointer_width = "64"),
    ))]
    for (name, flags, entry, failure) in [
        ("source", [].as_slice(), "closed.luau", None),
        ("bytecode", &["--bytecode"], "closed.luau", None),
        ("shebang", &[], "shebang.luau", Some(QUIET)),
    ] {
        let output = Command::new(fino)
            .current_dir(root)
            .arg("build")
            .args(flags)
            .args([entry, "-o", name])
            .output()?;
        assert!(output.status.success(), "{output:?}");
        check(root, root.join(name), &[], failure)?;
        check(root, root.join(name), &["write"], Some(QUIET))?;
    }
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn batch_print_continues_after_non_pipe_stdout_errors() -> io::Result<()> {
    const LIMITED: &str = r#"-- fino: script
local ctx, args = ...
local io = require("@fino/io")
if args[1] == "write" then
    io.write_line(ctx, "explicit output")
else
    print("first", "second")
end
io.write_error_line(ctx, "tail reached")
"#;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let fino = env!("CARGO_BIN_EXE_fino");
    fs::write(root.join("limited.luau"), LIMITED)?;
    fs::write(
        root.join("shebang.luau"),
        LIMITED.replacen("-- fino: script", "#!/usr/bin/env fino", 1),
    )?;

    for (args, strict) in [
        (&["limited.luau"][..], false),
        (&["limited.luau", "write"], true),
        (&["-e", LIMITED], true),
        (&["-i", "limited.luau"], true),
        (&["shebang.luau"], true),
    ] {
        let log = root.join("limited.log");
        let output = Command::new("/bin/sh")
            .current_dir(root)
            .args([
                "-c",
                "trap '' XFSZ && ulimit -f 0 && exec \"$@\"",
                "sh",
                fino,
            ])
            .args(args)
            .stdout(fs::File::create(&log)?)
            .output()?;
        assert_eq!(fs::metadata(log)?.len(), 0);
        if strict {
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("File too large"),
                "{output:?}"
            );
            assert!(!output.stderr.ends_with(b"tail reached\n"), "{output:?}");
        } else {
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stderr, b"tail reached\n");
        }
    }

    let output = Command::new(fino)
        .current_dir(root)
        .arg("limited.luau")
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"first\tsecond\n");
    assert_eq!(output.stderr, b"tail reached\n");
    Ok(())
}
