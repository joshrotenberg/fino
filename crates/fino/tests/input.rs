use std::{
    fs,
    io::{self, Write},
    path::Path,
    process::{Command, Output, Stdio},
};

use fino::mlua::{Function, Lua, LuaString};

/// Luau's native print and the piped REPL write through text-mode stdout,
/// which ends lines with CRLF on Windows (#213). Compare against LF there.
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
local io = require("@fino/io")
local types = require("@fino/io-types")
type Context = types.InputContext & types.ByteInputContext & types.OutputContext & types.WriteContext
local readLine = io.read_line
return {
    nextLine = readLine,
    nextBytes = io.read,
    main = function(ctx: Context, argv: {string})
        if argv[1] == "mixed" then
            assert(io.read(ctx, 2) == "AB")
            assert(readLine(ctx) == "rest")
            assert(io.read(ctx, 1) == "C")
        elseif argv[1] == "bytes" then
            while true do
                local chunk = io.read(ctx, 3)
                if chunk == nil then break end
                io.write(ctx, chunk)
            end
        elseif argv[1] == "copy" then
            while true do
                local line = readLine(ctx)
                if line == nil then break end
                io.write_line(ctx, line)
            end
        end
        return {first = if argv[1] == "first" then readLine(ctx) else nil, quantity = 4}
    end,
}"#;

fn run(entry: &Path, interactive: bool, mode: &str, bytes: &[u8]) -> io::Result<Output> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fino"));
    if interactive {
        command.arg("-i");
    }
    let mut child = command
        .arg(entry)
        .arg(mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(bytes)?;
    child.wait_with_output()
}

#[test]
fn checker_and_cli_accept_byte_lines_with_blank_input_and_eof() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let checked = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg("check")
        .arg(&entry)
        .output()?;
    assert!(checked.status.success(), "{checked:?}");
    assert!(checked.stderr.is_empty(), "{checked:?}");
    let output = run(&entry, false, "copy", b"one\r\n\na\0\xff\nlast\r")?;
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"one\n\na\0\xff\nlast\r\n");
    let empty = run(&entry, false, "copy", b"")?;
    assert!(empty.status.success(), "{empty:?}");
    assert!(empty.stdout.is_empty());

    fs::write(
        &entry,
        SCRIPT.replace(
            "io.write_line(ctx, line)",
            "io.write_line(ctx, readLine(ctx))",
        ),
    )?;
    let rejected = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg("check")
        .arg(&entry)
        .output()?;
    assert!(!rejected.status.success(), "{rejected:?}");
    let diagnostic = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        diagnostic.contains("io.write_line(ctx, readLine(ctx))") && diagnostic.contains("string?"),
        "{diagnostic}"
    );
    Ok(())
}

#[test]
fn piped_repl_and_script_share_stdin_in_order() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let output = run(
        &entry,
        true,
        "first",
        b"before prompt\nworkspace.first\nnextLine(ctx)\r\nscript input\nworkspace.quantity\nnextLine(ctx)\n",
    )?;
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(
        lf(&output.stdout),
        b"\"before prompt\"\n\"script input\"\n4\nnil\n"
    );
    Ok(())
}

#[test]
fn byte_line_and_repl_reads_share_the_buffer() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let output = run(&entry, true, "mixed",
        b"ABrest\r\nCworkspace.quantity\nnextBytes(ctx, 2)\nXYworkspace.quantity\nnextBytes(ctx, 1)\n")?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(lf(&output.stdout), b"4\n\"XY\"\n4\nnil\n");
    Ok(())
}

#[test]
fn an_embedded_host_supplies_its_own_byte_lines() -> fino::mlua::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let lua = Lua::new();
    let io = fino::standard_io(&lua)?;
    assert!(io.raw_get::<fino::mlua::Value>("read_line")?.is_nil());
    let mut lines = [b"\0\xff".as_slice(), b"".as_slice()].into_iter();
    io.raw_set(
        "read_line",
        lua.create_function_mut(move |lua, ()| {
            lines.next().map(|line| lua.create_string(line)).transpose()
        })?,
    )?;
    let ctx = lua.create_table()?;
    ctx.raw_set("io", io)?;
    let read: Function = fino::load_module(&lua, &entry)?.raw_get("nextLine")?;
    for expected in [Some(b"\0\xff".as_slice()), Some(b"".as_slice()), None] {
        let value = read.call::<Option<LuaString>>(&ctx)?;
        assert_eq!(
            value.map(|line| line.as_bytes().to_vec()).as_deref(),
            expected
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_terminal_read_can_be_cancelled_without_losing_the_live_repl() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let entry = dir.path().join("entry.luau");
    fs::write(&entry, SCRIPT)?;
    let output = Command::new("python3")
        .arg("-I")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/input_pty.py"))
        .arg(env!("CARGO_BIN_EXE_fino"))
        .arg(&entry)
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_pointer_width = "64"),
    windows,
))]
#[test]
fn relocated_bundles_read_stdin() -> io::Result<()> {
    let build = tempfile::tempdir()?;
    let install = tempfile::tempdir()?;
    let runner = build
        .path()
        .join(format!("fino{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_fino"), &runner)?;
    fs::write(build.path().join("entry.luau"), SCRIPT)?;
    let mut apps = Vec::new();
    for (name, flags) in [("source", &[][..]), ("bytecode", &["--bytecode"][..])] {
        let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let output = Command::new(&runner)
            .current_dir(build.path())
            .env("PATH", "")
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
        let input = b"hello\r\n\n\0\xff\ntail";
        for (mode, expected) in [
            ("copy", &b"hello\n\n\0\xff\ntail\n"[..]),
            ("bytes", &input[..]),
        ] {
            let mut child = Command::new(&app)
                .current_dir(install.path())
                .env("PATH", "")
                .arg(mode)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            child.stdin.take().unwrap().write_all(input)?;
            let output = child.wait_with_output()?;
            assert!(output.status.success(), "{output:?}");
            assert!(output.stderr.is_empty(), "{output:?}");
            assert_eq!(output.stdout, expected, "{app:?} {mode}");
        }
    }
    Ok(())
}
