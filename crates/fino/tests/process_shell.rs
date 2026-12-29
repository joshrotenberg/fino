#![cfg(unix)]

use std::{
    cell::Cell,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

use fino::{
    Entry, InlineLanguage, InterruptHandle, ProcessError,
    mlua::{self, Function, Lua, Table, Value},
};
use rustix::{
    fs::{Mode, OFlags, open},
    io::Errno,
    process::{Pid, test_kill_process},
};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/process-shell.luau")
}

fn pid(text: &str) -> Pid {
    Pid::from_raw(text.parse().expect("expected a numeric child PID"))
        .expect("expected a child PID")
}

fn assert_reaped(pid: Pid) {
    assert_eq!(test_kill_process(pid), Err(Errno::SRCH), "{pid:?}");
}

#[test]
fn cli_shell_fixture_checks_streams_and_settles_the_timeout() -> io::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let fixture = fixture();
    let checked = Command::new(cli).arg("check").arg(&fixture).output()?;
    assert!(checked.status.success(), "{checked:?}");
    let output = Command::new(cli).arg(fixture).output()?;
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut lines = stdout.lines();
    assert_eq!(lines.next(), Some("capture preserved both arguments"));
    let live = pid(lines.next().unwrap().strip_prefix("live ").unwrap());
    assert_eq!(lines.next(), Some("timeout settled"));
    assert_eq!(lines.next(), Some("follow-up completed"));
    assert_eq!(lines.next(), None);
    assert_reaped(live);
    Ok(())
}

#[test]
fn embedded_shell_reaps_the_live_child_before_the_follow_up() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let live = Rc::new(Cell::new(None::<Pid>));
    let settled = Rc::new(Cell::new(false));
    let seen = live.clone();
    let closed = settled.clone();
    lua.globals().raw_set(
        "print",
        lua.create_function(move |_, line: String| {
            if let Some(raw) = line.strip_prefix("live ") {
                let child = pid(raw);
                assert_eq!(test_kill_process(child), Ok(()));
                seen.set(Some(child));
            } else if line == "timeout settled" {
                assert_reaped(seen.get().expect("expected a live child"));
                closed.set(true);
            } else if line == "follow-up completed" {
                assert!(closed.get());
            }
            Ok(())
        })?,
    )?;
    let Entry::Script(script) = fino::load_entry(&lua, &fixture())? else {
        panic!("expected a shell fixture script");
    };
    script.call::<()>((ctx, lua.create_table()?))?;
    assert!(settled.get());
    assert_reaped(live.get().unwrap());
    Ok(())
}

#[test]
fn shell_scope_cancellation_terminates_a_background_command() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let fifo = temp.path().join("witness");
    let made = Command::new("mkfifo").arg(&fifo).output()?;
    assert!(made.status.success(), "{made:?}");
    let mut witness = File::from(
        open(
            &fifo,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(io::Error::from)?,
    );
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, fifo = ...
return task.scope(ctx, function(scope)
    scope.delay(5, function() error("background command never became ready") end)
    local child = process.spawn_shell(ctx, scope, [=[
        (
            exec 3>"$1"
            printf w >&3
            printf ready
            /bin/sleep 10
            printf escaped >&3
        ) &
        wait
    ]=], {fifo})
    assert(child.read_stdout(1) == "r")
    assert(scope.cancel())
end)
"#,
    )?;
    let status: String = script.call((ctx, fifo.to_str().unwrap()))?;
    assert_eq!(status, "cancelled");
    let mut byte = [0];
    witness.read_exact(&mut byte)?;
    assert_eq!(byte, [b'w']);

    // A background writer holds the FIFO until it exits. EOF observes its
    // termination even on systems where an orphan can remain as a zombie.
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match witness.read(&mut byte) {
            Ok(0) => break,
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(5));
            }
            result => panic!("background command did not terminate: {result:?}"),
        }
    }
    Ok(())
}

#[test]
fn captured_shell_timeout_preserves_partial_output_and_reaps() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let module: Table = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        "return require('@fino/process')",
    )?
    .call(())?;
    let shell: Function = module.raw_get("shell")?;
    let options = lua.create_table_from([("timeout_ms", 1200)])?;
    let error = shell
        .call::<Table>((
            &ctx,
            "printf '%s\\n' \"$$\"; printf partial-error >&2; exec /bin/sleep 30",
            Value::Nil,
            options,
        ))
        .unwrap_err();
    let failure = error.downcast_ref::<ProcessError>().expect("process error");
    assert_eq!(failure.kind, "timeout");
    let (stdout, stderr) = failure.partial_output().unwrap();
    assert_eq!(stderr, b"partial-error");
    assert_reaped(pid(std::str::from_utf8(stdout).unwrap().trim()));

    let next: Table = shell.call((&ctx, "printf recovered"))?;
    assert!(next.raw_get::<bool>("success")?);
    assert_eq!(next.raw_get::<String>("stdout")?, "recovered");
    Ok(())
}

#[test]
fn shell_rejects_malformed_arguments_before_calling_a_provider() -> mlua::Result<()> {
    let lua = Lua::new();
    fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local process = require("@fino/process")
local calls = 0
local ctx = {process = {run = function(argv)
    calls += 1
    return argv
end}}
for _, args in {false, {[1] = "one", [3] = "three"}, {[0] = "zero"}, {"one", 2}, {extra = "x"}} do
    local ok, failure = pcall(process.shell, ctx, "exit 0", args)
    assert(not ok and string.find(tostring(failure), "dense string sequence", 1, true))
end
local ok, failure = pcall(process.shell, ctx, 123)
assert(not ok and string.find(tostring(failure), "source must be a string", 1, true))
assert(calls == 0)
local args = setmetatable({"one", ""}, {
    __len = function() error("shell read a synthetic length") end,
    __iter = function() error("shell used a synthetic iterator") end,
})
local result = process.shell(ctx, "source", args)
assert(#result == 6 and result[1] == "/bin/sh" and result[2] == "-c")
assert(result[3] == "source" and result[4] == "fino-sh")
assert(result[5] == "one" and result[6] == "" and calls == 1)
"#,
    )?
    .call(())
}
