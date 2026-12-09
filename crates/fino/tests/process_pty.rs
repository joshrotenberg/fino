#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::{
    cell::Cell,
    io,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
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
