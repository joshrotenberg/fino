//! What a child sees of the environment, in the `fino` program and in a host.
#![cfg(unix)]

use std::{io, process::Command};

use fino::{
    InterruptHandle,
    mlua::{self, Lua},
    standard_context,
};

const RUN_THREE: &str = r#"
    local process = require("@fino/process")
    local ctx = ...
    local show = {"/bin/sh", "-c", 'echo "${KEPT-unset} ${CHANGED-unset} ${ADDED-unset}"'}
    local function run(options)
        return process.run(ctx, show, options).stdout
    end
    print(run() .. run({env = {CHANGED = "new", ADDED = "yes", KEPT = false}}) .. run())
"#;

/// Each of two commands prints what it sees once the other has started, in
/// both orders of starting. A third command comes after them.
const RUN_TOGETHER: &str = r#"
    local process = require("@fino/process")
    local task = require("@fino/task")
    local ctx = ...
    local show = 'echo "${KEPT-unset} ${CHANGED-unset} ${ADDED-unset}"'
    local meet = ': > "$1"; until test -e "$2"; do sleep 0.02; done; ' .. show
    local change = {CHANGED = "new", ADDED = "yes", KEPT = false}
    for _, order in {{"changed", "plain"}, {"plain", "changed"}} do
        local seen = {}
        task.scope(ctx, function(scope)
            for index, name in order do
                local mine, other = table.concat(order, "-") .. index, table.concat(order, "-") .. 3 - index
                scope.spawn(function()
                    local env = if name == "changed" then change else nil
                    seen[name] = process.shell(ctx, meet, {mine, other}, {env = env, timeout = 20}).stdout
                end)
            end
        end)
        print(seen.changed .. seen.plain .. process.shell(ctx, show).stdout)
    end
"#;

/// Run `source` in the `fino` program and return what it prints.
fn with_variables(source: &str) -> io::Result<Vec<u8>> {
    let directory = tempfile::tempdir()?;
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["-e", source])
        .current_dir(&directory)
        .env("KEPT", "kept")
        .env("CHANGED", "old")
        .env_remove("ADDED")
        .output()?;
    assert!(output.status.success(), "{output:?}");
    Ok(output.stdout)
}

#[test]
fn a_change_for_one_child_does_not_reach_the_next() -> io::Result<()> {
    let expected = "kept old unset\nunset new yes\nkept old unset\n\n";
    let seen = with_variables(RUN_THREE)?;
    assert_eq!(String::from_utf8_lossy(&seen), expected);
    Ok(())
}

#[test]
fn a_change_for_one_child_does_not_reach_another_that_runs_beside_it() -> io::Result<()> {
    let expected = "unset new yes\nkept old unset\nkept old unset\n\n".repeat(2);
    let seen = with_variables(RUN_TOGETHER)?;
    assert_eq!(String::from_utf8_lossy(&seen), expected);
    Ok(())
}

#[test]
fn a_host_can_change_its_environment_between_two_children() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = standard_context(&lua, InterruptHandle::default())?;
    let show = lua.load(
        r#"
        local ctx = ...
        return ctx.process.run({"/bin/sh", "-c", 'printf %s "${FINO_TEST_HOST-unset}"'}).stdout
        "#,
    );
    let show = show.into_function()?;
    assert_eq!(show.call::<String>(&ctx)?, "unset");
    // SAFETY: everything in this test program reads the environment through the
    // standard library, which locks it.
    unsafe { std::env::set_var("FINO_TEST_HOST", "set") };
    assert_eq!(show.call::<String>(&ctx)?, "set");
    Ok(())
}
