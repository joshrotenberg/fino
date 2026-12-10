#![cfg(all(feature = "mcp", unix))]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::{Value, json};

const FINO: &str = env!("CARGO_BIN_EXE_fino");

fn due_fixture(root: &Path, name: &str) -> std::io::Result<(PathBuf, impl Fn() -> Command)> {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let server = root.join("due-fixture");
    fs::write(
        &server,
        "#!/bin/sh\nexec \"$FINO_TEST_MCP_RUNNER\" \"$FINO_TEST_MCP_FIXTURE\" \"$@\"\n",
    )?;
    fs::set_permissions(&server, fs::Permissions::from_mode(0o755))?;
    let command = move || {
        let mut command = Command::new(FINO);
        command.env("FINO_TEST_MCP_RUNNER", FINO);
        command.env("FINO_TEST_MCP_FIXTURE", &fixture);
        command.arg("--mcp");
        command
    };
    Ok((server, command))
}

#[test]
fn due_shape_generates_a_shared_wrapper_and_preserves_optional_arguments()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let due_example = examples.join("mcp-due");
    let (server, command) = due_fixture(root.path(), "due-stdio.luau")?;
    let output = command()
        .arg(examples.join("mcp-file-summary/generate-wrapper.luau"))
        .arg("session_list")
        .arg(&server)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        fs::read(due_example.join("session-list.luau"))?,
        "wrapper drift"
    );
    fs::write(root.path().join("session-list.luau"), output.stdout)?;
    fs::copy(
        due_example.join("session-view.luau"),
        root.path().join("session-view.luau"),
    )?;

    let expected = json!({
        "outcome": "ok",
        "sessions": [
            {"session_id":"fixture-one", "state":"at-rest", "provider":"claude"},
            {"session_id":"fixture-two", "state":"idle"}
        ]
    });
    let name = "list.luau";
    let script = root.path().join(name);
    let source = fs::read_to_string(due_example.join(name))?;
    fs::write(&script, &source)?;
    let check = command().arg("check").arg(&script).output()?;
    assert!(check.status.success(), "{check:?}");
    let output = command()
        .arg(&script)
        .arg(&server)
        .arg(root.path())
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(serde_json::from_slice::<Value>(&output.stdout)?, expected);

    let bad = root.path().join(format!("bad-{name}"));
    fs::write(&bad, source.replace("\"at-rest\"", "\"unknown-state\""))?;
    let checked = command().arg("check").arg(&bad).output()?;
    assert_eq!(checked.status.code(), Some(1), "{checked:?}");
    let error = String::from_utf8_lossy(&checked.stderr);
    assert!(
        error.contains(&format!("bad-{name}:")) && error.contains("unknown-state"),
        "{error}"
    );
    let empty_filter = r#"
local ctx, argv = ...
local mcp = require("@fino/mcp")
local due = require("./session-list")
local json = require("@fino/json")
return mcp.with_stdio(ctx, {command = argv[1], args = {}}, function(client)
    return json.encode(due.call(client, {state = {}}))
end)
"#;
    let output = command()
        .current_dir(root.path())
        .args(["--lang", "luau", "-e", empty_filter])
        .arg(&server)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout)?,
        json!({"outcome":"ok", "sessions":[]})
    );
    Ok(())
}

#[test]
fn the_luau_due_workflow_streams_interrupts_and_follows_up_after_settlement()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/mcp-due/workflow.luau");
    let (server, command) = due_fixture(root.path(), "due-resident-stdio.luau")?;
    let check = command().arg("check").arg(&entry).output()?;
    assert!(check.status.success(), "{check:?}");

    for (name, provider) in [("claude", None), ("codex", Some("codex"))] {
        let workspace = root.path().join(name);
        fs::create_dir(&workspace)?;
        let output = command()
            .arg(&entry)
            .arg(&server)
            .arg(workspace)
            .args(provider)
            .output()?;
        assert!(output.status.success(), "{provider:?}: {output:?}");
        assert_eq!(
            String::from_utf8(output.stdout)?,
            concat!(
                "discovered 1 session(s)\n",
                "live oak\n",
                "cancelled first run\n",
                "live fino-due-\n",
                "live follow-up\n",
                "released session: fino-due-follow-up\n",
            )
        );

        let raced = root.path().join(format!("{name}-raced"));
        fs::create_dir(&raced)?;
        let output = command()
            .arg(&entry)
            .arg(&server)
            .arg(raced)
            .args(provider)
            .output()?;
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Due run settled before cancellation"),
            "{output:?}"
        );
        assert_eq!(
            String::from_utf8(output.stdout)?,
            "discovered 1 session(s)\nlive oak\n"
        );
    }
    Ok(())
}
