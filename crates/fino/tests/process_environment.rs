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

#[test]
fn a_change_for_one_child_does_not_reach_the_next() -> io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["-e", RUN_THREE])
        .env("KEPT", "kept")
        .env("CHANGED", "old")
        .env_remove("ADDED")
        .output()?;
    assert!(output.status.success(), "{output:?}");
    let expected = "kept old unset\nunset new yes\nkept old unset\n\n";
    assert_eq!(output.stdout, expected.as_bytes(), "{output:?}");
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
