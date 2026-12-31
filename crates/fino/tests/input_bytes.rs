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

/// Run `script` with a pipe that `feed` writes to, and return its output.
#[cfg(unix)]
fn run_fed(
    script: &str,
    feed: impl FnOnce(&mut dyn Write, &mut dyn Read) -> io::Result<()>,
) -> io::Result<String> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["-e", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let fed = feed(&mut input, &mut output);
    drop(input);
    let mut text = String::new();
    output.read_to_string(&mut text)?;
    let result = child.wait_with_output()?;
    assert!(result.status.success(), "{result:?}");
    fed?;
    Ok(text)
}

#[cfg(unix)]
#[test]
fn a_read_that_runs_out_of_time_keeps_its_input_for_the_next_read() -> io::Result<()> {
    // Each call takes the first part and waits for more until its time is up.
    // The script then asks for the second part.
    let script = r#"local ctx = ...
        local io, task = require("@fino/io"), require("@fino/task")
        local function late(read)
            local ok, err = pcall(task.with_timeout, ctx, 0.3, function() return read(ctx) end)
            assert(not ok and string.find(tostring(err), "deadline exceeded", 1, true), tostring(err))
            io.write(ctx, ".")
        end
        late(io.read_line)
        late(io.read_line)
        assert(io.read_line(ctx) == "first line")
        late(io.read_line)
        assert(io.read(ctx, 2) == "ab")
        assert(io.read(ctx, 100) == "c")
        assert(io.read(ctx, 100) == "d\n")
        io.write(ctx, ".")
        late(io.read_all)
        assert(io.read_line(ctx) == "one")
        assert(io.read(ctx, 1) == "t")
        assert(io.read_all(ctx, 6) == "wo\nend")
        assert(io.read(ctx, 1) == nil and io.read_line(ctx) == nil and io.read_all(ctx) == "")
        print("done")"#;
    let output = run_fed(script, |input, output| {
        let mut dot = [0];
        for part in [&b"first"[..], b" li", b"ne\nabc", b"d\n", b"one\ntwo\n"] {
            input.write_all(part)?;
            output.read_exact(&mut dot)?;
        }
        input.write_all(b"end")
    })?;
    assert_eq!(output, "done\n");
    Ok(())
}

#[cfg(unix)]
#[test]
fn input_that_arrives_around_the_time_limit_is_never_lost() -> io::Result<()> {
    // The numbers show a gap, a repetition and a line that was cut.
    let script = r#"local ctx = ...
        local io, task = require("@fino/io"), require("@fino/task")
        local lines, late, buffer, ended = 0, 0, "", false
        local function take(line)
            lines += 1
            assert(tonumber(line) == lines, `line {lines} is {line}`)
        end
        for turn = 1, math.huge do
            local limit = (turn % 7) * 0.0003
            if turn % 2 == 0 and buffer == "" then
                local ok, line = pcall(task.with_timeout, ctx, limit, function()
                    return io.read_line(ctx) or "end"
                end)
                if not ok then late += 1 elseif line == "end" then break else take(line) end
            else
                local part: string? = ""
                local ok = pcall(task.with_timeout, ctx, limit, function() part = io.read(ctx, 16) end)
                if not ok then late += 1 end
                if part == nil then break end
                buffer ..= part
                while true do
                    local at = string.find(buffer, "\n", 1, true)
                    if at == nil then break end
                    take(string.sub(buffer, 1, at - 1))
                    buffer = string.sub(buffer, at + 1)
                end
            end
        end
        assert(buffer == "")
        print(lines, late > 0)"#;
    const LINES: usize = 20_000;
    let output = run_fed(script, |input, _| {
        let text: String = (1..=LINES).map(|line| format!("{line}\n")).collect();
        let mut rest = text.as_bytes();
        let mut step = 1;
        while !rest.is_empty() {
            step = step * 31 % 257;
            let (part, next) = rest.split_at(rest.len().min(step));
            input.write_all(part)?;
            rest = next;
            thread::sleep(Duration::from_micros(step as u64 * 7));
        }
        Ok(())
    })?;
    assert_eq!(output, format!("{LINES}\ttrue\n"));
    Ok(())
}

#[test]
fn read_all_uses_a_read_function_that_replaces_the_one_of_the_cli() -> io::Result<()> {
    let result = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args([
            "-e",
            r#"local ctx = ...
            local fake = table.clone(ctx.io)
            local parts = {"abc", "def"}
            fake.read = function(size)
                local part = table.remove(parts, 1)
                -- `gsub` also returns a count, which must not end the input.
                if part == nil then return nil end
                return string.gsub(part, "x", "")
            end
            print(require("@fino/io").read_all({io = fake}))"#,
        ])
        .stdin(Stdio::null())
        .output()?;
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"abcdef\n");
    Ok(())
}
