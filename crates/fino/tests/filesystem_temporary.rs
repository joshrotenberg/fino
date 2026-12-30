use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use fino::{
    Entry, InlineLanguage, InterruptHandle, Interrupted,
    mlua::{self, Function, Lua, Table},
};

/// `print` in a file run writes CRLF on Windows, like Luau's native print
/// (#213). Compare against LF there. `-i` and `-e` runs write LF everywhere,
/// so compare their output exactly.
fn lf(stdout: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        String::from_utf8_lossy(stdout)
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        stdout.to_vec()
    }
}

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fs-temporary.luau")
}

fn context(lua: &Lua, interrupt: InterruptHandle) -> mlua::Result<Table> {
    let ctx = fino::standard_context(lua, interrupt)?;
    ctx.raw_set("fs", fino::disk_filesystem(lua)?)?;
    ctx.raw_set("path", fino::native_paths(lua)?)?;
    Ok(ctx)
}

#[test]
fn temporary_paths_are_scoped_in_the_cli_and_a_rust_host() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let parent = temp.path();
    let sentinel = parent.join("keep.txt");
    fs::write(&sentinel, "keep")?;
    let cli = env!("CARGO_BIN_EXE_fino");
    let script = example();
    let checked = Command::new(cli).arg("check").arg(&script).output()?;
    assert!(checked.status.success(), "{checked:?}");
    let output = Command::new(cli).arg(&script).arg(parent).output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        lf(&output.stdout),
        b"completed\nerror\ncancelled\ncompleted\n"
    );
    assert_eq!(fs::read_dir(parent)?.count(), 1);

    let lua = Lua::new();
    let ctx = context(&lua, InterruptHandle::default())?;
    lua.globals()
        .raw_set("print", lua.create_function(|_, _: String| Ok(()))?)?;
    let Entry::Script(script) = fino::load_entry(&lua, &script)? else {
        panic!("expected the temporary filesystem script");
    };
    let args = lua.create_sequence_from([parent.to_str().unwrap()])?;
    script.call::<()>((&ctx, args))?;
    assert_eq!(fs::read_dir(parent)?.count(), 1);
    assert_eq!(fs::read_to_string(sentinel)?, "keep");

    // No parent uses the system temporary directory. The fixture asserts the
    // allocated paths are gone after each of the four scopes on this VM.
    script.call::<()>((&ctx, lua.create_table()?))?;
    Ok(())
}

#[test]
fn host_interrupt_cleans_temporary_paths_before_reusing_the_vm() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let parent = temp.path();
    let lua = Lua::new();
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    let ctx = context(&lua, interrupt.clone())?;
    let real_clock: Table = ctx.raw_get("task")?;
    let test_clock = lua.create_table()?;
    test_clock.raw_set(
        "with_resources",
        real_clock.raw_get::<Function>("with_resources")?,
    )?;
    test_clock.raw_set("now", lua.create_function(|_, ()| Ok(0.0))?)?;
    let request = interrupt.clone();
    let observed_parent = parent.to_owned();
    test_clock.raw_set(
        "wait_until",
        lua.create_function(move |_, _: f64| {
            assert_eq!(fs::read_dir(&observed_parent)?.count(), 2);
            assert!(request.request());
            request.check()
        })?,
    )?;
    ctx.raw_set("task", test_clock)?;

    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local fs = require("@fino/fs")
local task = require("@fino/task")
local ctx, parent, suspend = ...
return task.scope(ctx, function(scope)
    local dir = fs.temp_dir(ctx, scope, parent)
    local file = fs.temp_file(ctx, scope, parent)
    fs.write(ctx, ctx.path.join(dir, "report.txt"), "report")
    fs.write(ctx, file, "data")
    if suspend then
        scope.wait(60)
        error("interrupted scope resumed")
    end
end)
"#,
    )?;
    let arg = parent.to_str().unwrap();
    let error = interrupt
        .run(|| script.call::<String>((&ctx, arg, true)))
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    assert_eq!(fs::read_dir(parent)?.count(), 0);
    ctx.raw_set("task", real_clock)?;
    assert_eq!(
        interrupt.run(|| script.call::<String>((&ctx, arg, false)))?,
        "completed"
    );
    assert_eq!(fs::read_dir(parent)?.count(), 0);
    Ok(())
}

#[test]
fn temporary_paths_under_a_missing_parent_fail_without_creating_it() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let missing = temp.path().join("missing");
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(example())
        .arg(&missing)
        .output()?;
    assert!(!output.status.success(), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("fs.temp_dir") && error.contains("missing"),
        "{error}"
    );
    assert!(!missing.exists());
    Ok(())
}

#[test]
fn a_cleanup_error_surfaces_and_other_paths_are_still_removed() -> mlua::Result<()> {
    let temp = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = context(&lua, InterruptHandle::default())?;
    lua.globals().raw_set(
        "replace_with_directory",
        lua.create_function(|_, path: String| {
            fs::remove_file(&path)?;
            fs::create_dir(&path)?;
            Ok(())
        })?,
    )?;
    let script = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
local fs = require("@fino/fs")
local task = require("@fino/task")
local ctx, parent = ...
return task.scope(ctx, function(scope)
    local dir = fs.temp_dir(ctx, scope, parent)
    fs.write(ctx, ctx.path.join(dir, "report.txt"), "report")
    local file = fs.temp_file(ctx, scope, parent)
    replace_with_directory(file)
end)
"#,
    )?;
    let error = script
        .call::<String>((&ctx, temp.path().to_str().unwrap()))
        .unwrap_err();
    assert!(
        error.to_string().contains("fs.temp_file cleanup:"),
        "{error}"
    );
    let mut names = fs::read_dir(temp.path())?;
    let remaining = names.next().unwrap()?;
    assert!(remaining.file_type()?.is_dir());
    assert_eq!(fs::read_dir(remaining.path())?.count(), 0);
    assert!(names.next().is_none());
    Ok(())
}
