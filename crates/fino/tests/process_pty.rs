#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::{
    cell::Cell,
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

use fino::{
    Entry, InlineLanguage, InterruptHandle,
    mlua::{self, Lua},
};
use rustix::{
    io::Errno,
    process::{Pid, test_kill_process},
};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/process-pty.luau")
}

fn live_pid(line: &str) -> Pid {
    Pid::from_raw(line.strip_prefix("live ").unwrap().parse().unwrap()).unwrap()
}

#[test]
fn cli_pty_checks_and_runs_with_piped_host_stdio() -> io::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let path = fixture();
    let checked = Command::new(cli).arg("check").arg(&path).output()?;
    assert!(checked.status.success(), "{checked:?}");
    let output = Command::new(cli).arg(path).output()?;
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut lines = stdout.lines();
    live_pid(lines.next().unwrap());
    assert_eq!(lines.next(), Some("terminal resized to 37 101"));
    assert_eq!(lines.next(), Some("terminal scope cancelled"));
    assert_eq!(
        lines.next(),
        Some("follow-up terminal handled Ctrl-C with status 7")
    );
    assert_eq!(lines.next(), None);
    Ok(())
}

#[test]
fn embedded_pty_reaps_its_child_before_reusing_the_vm() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let live = Rc::new(Cell::new(None::<Pid>));
    let reaped = Rc::new(Cell::new(false));
    let observed = live.clone();
    let closed = reaped.clone();
    lua.globals().raw_set(
        "print",
        lua.create_function(move |_, line: String| {
            if line.starts_with("live ") {
                let pid = live_pid(&line);
                assert_eq!(test_kill_process(pid), Ok(()));
                observed.set(Some(pid));
            } else if line == "terminal scope cancelled" {
                let pid = observed.get().expect("expected a live terminal child");
                assert_eq!(test_kill_process(pid), Err(Errno::SRCH), "{pid:?}");
                closed.set(true);
            } else if line == "follow-up terminal handled Ctrl-C with status 7" {
                assert!(closed.get());
            }
            Ok(())
        })?,
    )?;
    let Entry::Script(script) = fino::load_entry(&lua, &fixture())? else {
        panic!("expected the terminal fixture script");
    };
    script.call::<()>((ctx, lua.create_table()?))?;
    assert!(reaped.get());
    Ok(())
}

#[test]
fn pty_validates_dimensions_and_recovers_from_an_exec_failure() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let marker = temp.path().join("unwanted-child");
    let missing = temp.path().join("missing-executable");
    std::fs::write(temp.path().join("expected-directory"), [])?;
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, marker, missing, directory = ...
local saved
local completed = task.scope(ctx, function(scope)
    local command = {"/bin/sh", "-c", [=[printf started > "$1"]=], "pty", marker}
    for _, options in {{rows = 0}, {columns = 65536}, {rows = 1.5}, {columns = "80"}} do
        local ok, err = pcall(process.spawn_pty, ctx, scope, command, options)
        assert(not ok and string.find(tostring(err), "integer between 1 and 65535", 1, true))
    end
    local started, failure = pcall(process.spawn_pty, ctx, scope, {missing})
    assert(not started and string.find(tostring(failure), "ctx.process.spawn_pty: spawn", 1, true))
    local checked = process.spawn_pty(ctx, scope, {"/bin/sh", "-c", "test -f expected-directory"},
        {cwd = directory})
    assert(checked.wait().success)
    saved = ctx.process.spawn_pty(scope.resource_owner(), {"/bin/sleep", "30"})
    local ok, err = pcall(saved.resize, 24, 0)
    assert(not ok and string.find(tostring(err), "columns must be an integer", 1, true))
end)
assert(completed == "completed")
local ok, err = pcall(saved.try_read, 1)
assert(not ok and string.find(tostring(err), "terminal scope has closed", 1, true))
"#,
    )?;
    script.call::<()>((
        ctx,
        marker.to_str().unwrap(),
        missing.to_str().unwrap(),
        temp.path().to_str().unwrap(),
    ))?;
    assert!(!marker.exists());
    Ok(())
}

/// Run a script with `process`, `task`, `ctx` and `read(terminal)`, which
/// reads to the end. A script that hangs fails the test.
fn with_terminal(body: &str) -> io::Result<()> {
    let source = format!(
        r#"
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = ...
local function read(terminal): string
    local output = ""
    for chunk in terminal.read do
        output ..= chunk
    end
    return output
end
{body}
"#
    );
    let mut fino = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["-e", &source])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let started = Instant::now();
    while fino.try_wait()?.is_none() {
        if started.elapsed() > Duration::from_secs(60) {
            fino.kill()?;
            panic!("the script hangs: {:?}", fino.wait_with_output()?);
        }
        thread::sleep(Duration::from_millis(5));
    }
    let output = fino.wait_with_output()?;
    assert!(output.status.success(), "{output:?}");
    Ok(())
}

#[test]
fn the_output_of_a_short_program_is_never_lost() -> io::Result<()> {
    with_terminal(
        r#"
for attempt = 1, 300 do
    task.scope(ctx, function(scope)
        local terminal = process.spawn_pty(ctx, scope, {"stty", "size"}, {rows = 30, columns = 100})
        local output = read(terminal)
        assert(output == "30 100\r\n", `attempt {attempt}: {output}`)
        assert(terminal.wait().success)
    end)
end
"#,
    )
}

#[test]
fn output_can_be_read_long_after_the_program_wrote_it() -> io::Result<()> {
    with_terminal(
        r#"
task.scope(ctx, function(scope)
    local late = process.spawn_pty(ctx, scope, {"stty", "size"}, {rows = 30, columns = 100})
    scope.wait(1.5)
    assert(read(late) == "30 100\r\n")
    assert(late.wait().success)

    local waited = process.spawn_pty(ctx, scope, {"/bin/sh", "-c", "echo one; echo two; exit 3"})
    assert(waited.wait().status == 3)
    scope.wait(1)
    assert(waited.read(5) == "one\r\n")
    assert(read(waited) == "two\r\n")

    -- One task waits for the program while another reads from it.
    local both = process.spawn_pty(ctx, scope, {"/bin/sh", "-c", "head -c 200000 /dev/zero | tr '\\0' x"})
    local output = ""
    scope.spawn(function()
        output = read(both)
    end)
    assert(both.wait().success)
    while #output == 0 do
        scope.wait(0.01)
    end
    assert(output == string.rep("x", 200000), #output)
end)
"#,
    )
}

#[test]
fn a_program_that_nobody_reads_can_be_stopped() -> io::Result<()> {
    with_terminal(
        r#"
task.scope(ctx, function(scope)
    -- The program is held up long before the signal, with nowhere to write.
    local terminal = process.spawn_pty(ctx, scope, {"yes"})
    scope.delay(0.5, function()
        terminal.signal("KILL")
        terminal.signal("KILL")
    end)
    assert(terminal.wait().signal == 9)
    assert(terminal.signal("TERM") == false)
    assert(#read(terminal) > 0)

    -- A signal to a program that has only its unread output left. CONT does
    -- nothing to one that still runs.
    local ended = process.spawn_pty(ctx, scope, {"echo", "unread"})
    scope.wait(0.3)
    ended.signal("CONT")
    assert(read(ended) == "unread\r\n")
    assert(ended.wait().success)

    -- On macOS ps runs as root, and root's programs tell less about themselves.
    local other = process.spawn_pty(ctx, scope, {"ps", "-o", "pid=", "-p", "1"})
    assert(other.wait().success)
    assert(string.match(read(other), "%d+") == "1")

    -- Another process group writes while the program ends.
    local source = "set -m; yes & sleep 0.1"
    local noisy = process.spawn_pty(ctx, scope, {"/bin/sh", "-c", source})
    assert(noisy.wait().success)
    assert(#noisy.read() > 0)
    local followed = process.spawn_pty(ctx, scope, {"/bin/sh", "-c", source})
    scope.spawn(function()
        for _ in followed.read do
        end
    end)
    assert(followed.wait().success)
    -- On Linux the other group writes on, and the reader with it.
    scope.cancel()
end)
"#,
    )
}

#[test]
fn unread_output_does_not_hold_up_the_end_of_a_scope() -> io::Result<()> {
    with_terminal(
        r#"
for _, source in {
    "echo unread",
    "echo unread; exec sleep 60",
    "while :; do echo unread; done",
    -- Another process group writes while the program ends.
    "set -m; yes & sleep 0.1",
} do
    for _, delay in {0, 0.02, 0.1, 0.2} do
        local started = os.clock()
        task.scope(ctx, function(scope)
            process.spawn_pty(ctx, scope, {"/bin/sh", "-c", source})
            scope.wait(delay)
        end)
        local took = os.clock() - started - delay
        assert(took < 5, `{source} after {delay}: {took}`)
    end
end
"#,
    )
}
