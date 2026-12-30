use std::{fs, path::Path, process::Command};

use fino::{InterruptHandle, standard_context};
use mlua::{Function, Lua, Table, Value};

fn module(lua: &Lua, directory: &Path) -> mlua::Result<Table> {
    let entry = directory.join("process.luau");
    fs::write(&entry, "return require('@fino/process')")?;
    fino::load_module(lua, &entry)
}

#[test]
fn the_host_process_id_is_available_to_an_embedded_script() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    let id: Function = module(&lua, temp.path())?.raw_get("id")?;
    assert_eq!(id.call::<u32>(ctx)?, std::process::id());
    Ok(())
}

#[test]
fn a_host_can_leave_out_each_lookup() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = lua.create_table_from([("process", lua.create_table()?)])?;
    let process = module(&lua, temp.path())?;
    for (name, message) in [
        ("id", "does not support process id lookup"),
        ("parent_id", "does not support parent process lookup"),
        ("alive", "does not support process liveness lookup"),
    ] {
        let lookup: Function = process.raw_get(name)?;
        let error = lookup.call::<Value>((&ctx, 1)).unwrap_err().to_string();
        assert!(error.contains(message), "{name}: {error}");
    }
    Ok(())
}

#[test]
fn values_that_cannot_be_a_process_id_raise() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    let alive: Function = module(&lua, temp.path())?.raw_get("alive")?;
    let above = if cfg!(windows) {
        f64::from(u32::MAX) + 1.0
    } else {
        f64::from(i32::MAX) + 1.0
    };
    for pid in [0.0, -1.0, -7.0, 1.5, above, 1e300, f64::INFINITY, f64::NAN] {
        let error = alive.call::<bool>((&ctx, pid)).unwrap_err().to_string();
        assert!(
            error.contains("ctx.process.alive: pid must be a whole number between 1 and"),
            "{pid}: {error}"
        );
    }
    for value in [Value::Nil, Value::String(lua.create_string("1")?)] {
        let error = alive.call::<bool>((&ctx, value)).unwrap_err().to_string();
        assert!(error.contains("pid must be a whole number"), "{error}");
    }
    Ok(())
}

#[test]
fn the_cli_reports_its_own_process_id() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("ids.luau");
    fs::write(
        &script,
        r#"--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)
print(process.id(ctx))
"#,
    )?;
    let fino = env!("CARGO_BIN_EXE_fino");
    let check = Command::new(fino).arg("check").arg(&script).output()?;
    assert!(check.status.success(), "{check:?}");
    let child = Command::new(fino)
        .arg(&script)
        .stdout(std::process::Stdio::piped())
        .spawn()?;
    let pid = child.id();
    let output = child.wait_with_output()?;
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout)?.trim(), pid.to_string());
    Ok(())
}

#[cfg(windows)]
#[test]
fn parent_and_liveness_lookups_are_unsupported_on_windows() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    let process = module(&lua, temp.path())?;
    for name in ["parent_id", "alive"] {
        let lookup: Function = process.raw_get(name)?;
        let error = lookup.call::<Value>((&ctx, 1)).unwrap_err();
        let failure = error
            .downcast_ref::<fino::ProcessError>()
            .expect("typed error");
        assert_eq!(failure.kind, "unsupported");
        assert!(failure.to_string().contains(&format!("ctx.process.{name}")));
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn liveness_follows_a_child_until_it_is_reaped() -> Result<(), Box<dyn std::error::Error>> {
    use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};

    let temp = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    let process = module(&lua, temp.path())?;
    let parent: Function = process.raw_get("parent_id")?;
    assert_eq!(
        parent.call::<Option<u32>>(&ctx)?,
        Some(std::os::unix::process::parent_id()).filter(|pid| *pid != 0)
    );
    let alive: Function = process.raw_get("alive")?;
    assert!(alive.call::<bool>((&ctx, std::process::id()))?);

    let mut child = Command::new("/bin/cat")
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    let pid = child.id();
    assert!(alive.call::<bool>((&ctx, pid))?);
    drop(child.stdin.take());
    // Wait for the exit without reaping, so the id still belongs to the child.
    waitid(
        WaitId::Pid(Pid::from_child(&child)),
        WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
    )?;
    assert!(alive.call::<bool>((&ctx, pid))?, "unreaped child");
    assert!(child.wait()?.success());
    assert!(!alive.call::<bool>((&ctx, pid))?, "reaped child");
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_process_of_another_user_counts_as_alive() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::process::CommandExt;

    let temp = tempfile::tempdir()?;
    let script = temp.path().join("alive.luau");
    fs::write(
        &script,
        r#"-- fino: script
local process = require("@fino/process")
local ctx = ...
-- Process 1 belongs to root, which an unprivileged caller cannot signal.
print(process.alive(ctx, 1))
"#,
    )?;
    let fino = env!("CARGO_BIN_EXE_fino");
    let mut command = Command::new(fino);
    if rustix::process::geteuid().is_root() {
        // Drop privileges from a copy that the other user can reach and run.
        use std::os::unix::fs::PermissionsExt;
        let copy = temp.path().join("fino");
        // A copy written by this process could still be open for writing in a
        // child that another test starts, and then it cannot run.
        assert!(Command::new("cp").arg(fino).arg(&copy).status()?.success());
        for path in [temp.path(), &copy, &script] {
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
        command = Command::new(copy);
        command.uid(65534).gid(65534);
    }
    let output = command.arg(&script).current_dir("/").output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout)?, "true\n");
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_script_finds_its_caller_and_checks_a_finished_child() -> Result<(), Box<dyn std::error::Error>>
{
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("ids.luau");
    fs::write(
        &script,
        r#"--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx = host.arguments(...)

local parent = assert(process.parent_id(ctx), "no visible parent")
assert(process.alive(ctx, parent) and process.alive(ctx, process.id(ctx)))
task.scope(ctx, function(scope)
    local child = process.spawn(ctx, scope, {"/bin/cat"})
    assert(process.alive(ctx, child.pid))
    child.close_stdin()
    assert(child.wait().success)
    assert(not process.alive(ctx, child.pid), "reaped child")
end)
assert(not pcall(process.alive, ctx, 0))
assert(not pcall(process.alive, ctx, -1))
print(parent)
"#,
    )?;
    let fino = env!("CARGO_BIN_EXE_fino");
    let check = Command::new(fino).arg("check").arg(&script).output()?;
    assert!(check.status.success(), "{check:?}");
    let output = Command::new(fino).arg(&script).output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout)?.trim(),
        std::process::id().to_string()
    );
    Ok(())
}
