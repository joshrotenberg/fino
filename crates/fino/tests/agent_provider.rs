use std::{
    path::{Path, PathBuf},
    process::Command,
};

use fino::{
    load_module,
    mlua::{Function, Lua, Table, Value},
};

const OUTCOME: &str = "cancelled / finished follow-up / finished one-shot";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/agent-provider")
        .join(name)
}

#[test]
fn agent_types_and_mock_work_in_the_cli() {
    let entry = fixture("main.luau");
    let check = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg("check")
        .arg(&entry)
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );

    let run = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(&entry)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim_end(), OUTCOME);
}

#[test]
fn agent_operations_require_an_explicit_context_grant() -> fino::mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, Default::default())?;
    assert!(ctx.raw_get::<Value>("agent")?.is_nil());

    let entry = load_module(&lua, &fixture("main.luau"))?;
    let exercise: Function = entry.raw_get("exercise")?;
    let error = exercise.call::<String>(&ctx).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("host does not provide an agent provider")
    );

    let mock = load_module(&lua, &fixture("mock.luau"))?;
    let fake: Table = mock.raw_get::<Function>("new")?.call(())?;
    ctx.raw_set("agent", fake.raw_get::<Table>("provider")?)?;
    assert_eq!(
        exercise.call::<String>((ctx, fake.raw_get::<Function>("advance")?))?,
        OUTCOME
    );
    Ok(())
}

#[test]
fn the_checker_rejects_a_non_string_run_id() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        fixture("../agent-runner/agent.luau"),
        dir.path().join("agent.luau"),
    )
    .unwrap();
    let entry = dir.path().join("entry.luau");
    std::fs::write(
        &entry,
        r#"--!strict
local agent = require("./agent")
return function(ctx: agent.Context)
    return agent.connect(ctx).interrupt(42)
end"#,
    )
    .unwrap();
    let error = fino::check_file(&entry).unwrap_err();
    assert!(
        error.contains("interrupt(42)") && error.contains("'string'") && error.contains("'number'"),
        "{error}"
    );
}
