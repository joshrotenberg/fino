use fino::mlua::{self, Lua, LuaString, Value};
use std::{
    cell::RefCell,
    io::{self, Cursor, Read, Write},
    path::Path,
    process::{Command, Stdio},
    rc::Rc,
    sync::mpsc,
    thread,
    time::Duration,
};

const COPY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/stdio-bytes.luau");

#[test]
fn strict_byte_copy_runs_with_caller_owned_input_and_output() -> mlua::Result<()> {
    let checked = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["check", COPY])
        .output()?;
    assert!(checked.status.success(), "{checked:?}");
    let bytes: Vec<u8> = (0..=255).cycle().take(12_345).collect();
    let lua = Lua::new();
    let io = fino::standard_io(&lua)?;
    assert!(io.raw_get::<Value>("read")?.is_nil());
    let mut source = Cursor::new(bytes.clone());
    io.raw_set(
        "read",
        lua.create_function_mut(move |lua, size: usize| {
            assert_eq!(size, 4096);
            let mut buffer = [0; 257];
            let n = source.read(&mut buffer)?;
            if n == 0 {
                Ok(None)
            } else {
                lua.create_string(&buffer[..n]).map(Some)
            }
        })?,
    )?;
    let captured = Rc::new(RefCell::new(Vec::new()));
    let sink = captured.clone();
    io.raw_set(
        "write",
        lua.create_function(move |_, chunk: LuaString| {
            sink.borrow_mut().extend_from_slice(&chunk.as_bytes());
            Ok(())
        })?,
    )?;
    let ctx = lua.create_table_from([("io", io)])?;
    let fino::Entry::Script(copy) = fino::load_entry(&lua, Path::new(COPY))? else {
        panic!("expected script");
    };
    copy.call::<()>((ctx, lua.create_table()?))?;
    assert_eq!(*captured.borrow(), bytes);
    Ok(())
}

#[test]
fn cli_delivers_a_short_binary_chunk_while_the_pipe_is_open() -> io::Result<()> {
    let script = r#"local ctx = ...
        local io = require("@fino/io")
        io.write(ctx, assert(io.read(ctx, 4096)))"#;
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["-e", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut writer = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let (send, received) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut chunk = Vec::new();
        let result = output.read_to_end(&mut chunk).map(|_| chunk);
        let _ = send.send(result);
    });
    writer.write_all(&[0, 255, 13])?;
    let observation = received.recv_timeout(Duration::from_secs(5));
    drop(writer);
    if observation.is_err() {
        child.kill()?;
    }
    let result = child.wait_with_output()?;
    reader.join().unwrap();
    assert_eq!(
        observation.expect("expected output before closing stdin")?,
        [0, 255, 13]
    );
    assert!(result.status.success(), "{result:?}");
    Ok(())
}

#[test]
fn sizes_are_checked_before_consuming_stdin_and_eof_returns_nil() -> io::Result<()> {
    let script = r#"local ctx = ...
        for _, size in {0, -1, 1.5, 16385, math.huge, 0/0, "8", true} do
            local ok, err = pcall(ctx.io.read, size)
            assert(not ok and string.find(tostring(err), "read size", 1, true))
        end
        assert(not pcall(ctx.io.read))
        assert(ctx.io.read(1) == "a")
        assert(ctx.io.read(16384) == "b")
        assert(ctx.io.read(1) == nil and ctx.io.read(16384) == nil)"#;
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["-e", script])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(b"ab")?;
    let result = child.wait_with_output()?;
    assert!(result.status.success(), "{result:?}");
    Ok(())
}

#[test]
fn read_all_returns_the_rest_of_the_input_or_an_error_over_its_limit() -> io::Result<()> {
    // 40,000 bytes take more than one read. The first line is read before.
    let mut input = b"first\n".to_vec();
    input.extend((0..=255u8).cycle().take(40_000));
    for (call, expected) in [
        ("io.read_all(ctx)", None),
        ("io.read_all(ctx, 40000)", None),
        (
            "io.read_all(ctx, 39999)",
            Some("io.read_all: the input is larger than 39999 bytes"),
        ),
        (
            "io.read_all(ctx, 0)",
            Some("io.read_all: the input is larger than 0 bytes"),
        ),
        (
            "io.read_all(ctx, -1)",
            Some("max_bytes must be a whole number, zero or greater"),
        ),
        ("io.read_all(ctx, 1.5)", Some("max_bytes must be")),
        ("io.read_all(ctx, math.huge)", Some("max_bytes must be")),
        ("io.read_all(ctx, \"9\" :: any)", Some("max_bytes must be")),
    ] {
        let script = format!(
            r#"--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)
assert(io.read_line(ctx) == "first")
local text = {call}
assert(io.read_all(ctx, 0) == "")
io.write(ctx, text)
"#
        );
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("all.luau");
        std::fs::write(&path, script)?;
        let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
            .arg(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // A script that stops at the limit closes the pipe early.
        let _ = child.stdin.take().unwrap().write_all(&input);
        let result = child.wait_with_output()?;
        let error = String::from_utf8_lossy(&result.stderr);
        match expected {
            None => {
                assert!(result.status.success(), "{call}: {error}");
                assert_eq!(result.stdout, input[6..], "{call}");
            }
            Some(expected) => {
                assert_eq!(result.status.code(), Some(1), "{call}: {error}");
                assert!(error.contains(expected), "{call}: {error}");
                assert!(result.stdout.is_empty(), "{call}");
            }
        }
    }
    Ok(())
}
