#![cfg(all(feature = "mcp", unix))]

use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

use serde_json::{Value, json};

const FINO: &str = env!("CARGO_BIN_EXE_fino");

#[test]
fn due_shape_generates_a_shared_wrapper_and_preserves_optional_arguments()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let due_example = examples.join("mcp-due");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/due-stdio.luau");
    let server = root.path().join("due-fixture");
    fs::write(
        &server,
        "#!/bin/sh\nexec \"$FINO_TEST_MCP_RUNNER\" \"$FINO_TEST_MCP_FIXTURE\"\n",
    )?;
    fs::set_permissions(&server, fs::Permissions::from_mode(0o755))?;
    let command = || {
        let mut command = Command::new(FINO);
        command.env("FINO_TEST_MCP_RUNNER", FINO);
        command.env("FINO_TEST_MCP_FIXTURE", &fixture);
        command.arg("--mcp");
        command
    };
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
    for name in ["list.clj", "list.luau"] {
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
    }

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
