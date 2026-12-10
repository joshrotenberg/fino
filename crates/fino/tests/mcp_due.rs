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

#[test]
fn the_luau_seguimi_workflow_recovers_a_review_and_advances_to_a_new_turn()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/mcp-seguimi");
    let entry = example.join("main.luau");
    let recovery = example.join("recover.luau");
    let (server, command) = due_fixture(root.path(), "seguimi-stdio.luau")?;
    let checkpoint = root.path().join("latest-review.json");
    for entry in [&entry, &recovery] {
        let check = command().arg("check").arg(entry).output()?;
        assert!(check.status.success(), "{entry:?}: {check:?}");
    }
    let observe = |turn: u32, mode: &str| -> std::io::Result<_> {
        fs::write(
            root.path().join("case.json"),
            json!({"turn":turn,"mode":mode}).to_string(),
        )?;
        command()
            .arg(&entry)
            .arg(&server)
            .arg(root.path())
            .arg("observed-session")
            .arg(&checkpoint)
            .output()
    };
    let recover = || Command::new(FINO).arg(&recovery).arg(&checkpoint).output();

    let first = observe(1, "review")?;
    assert!(first.status.success(), "{first:?}");
    assert_eq!(first.stdout, fs::read(&checkpoint)?);
    let report: Value = serde_json::from_slice(&first.stdout)?;
    assert_eq!(report["session_id"], "observed-session");
    assert_eq!(report["turn"], 1);
    assert_eq!(report["reviewer"], "claude");
    assert_eq!(report["reviewer_session_id"], "review-worker-1");
    assert_eq!(report["findings"][0]["evidence"], "count.luau:1");
    let recovered = recover()?;
    assert!(recovered.status.success(), "{recovered:?}");
    assert_eq!(recovered.stdout, first.stdout);

    let repeated = observe(1, "do_not_launch")?;
    assert!(repeated.status.success(), "{repeated:?}");
    assert_eq!(repeated.stdout, first.stdout);
    for (turn, mode, error) in [
        (1, "rewritten", "observed turn differs from the checkpoint"),
        (2, "open", "latest turn has not completed"),
        (2, "bad_reply", "expected a findings array"),
        (2, "bad_severity", "invalid finding severity"),
        (2, "same_session", "reviewer reused the observed session"),
        (2, "ambiguous", "review reply contains multiple JSON blocks"),
    ] {
        let invalid = observe(turn, mode)?;
        assert_eq!(invalid.status.code(), Some(1), "{invalid:?}");
        assert!(
            String::from_utf8_lossy(&invalid.stderr).contains(error),
            "{invalid:?}"
        );
        assert_eq!(fs::read(&checkpoint)?, first.stdout);
    }

    let second = observe(2, "fenced")?;
    assert!(second.status.success(), "{second:?}");
    let report: Value = serde_json::from_slice(&second.stdout)?;
    assert_eq!(report["turn"], 2);
    assert_eq!(report["reviewer_session_id"], "review-worker-2");
    assert_eq!(report["findings"], json!([]));
    let recovered = recover()?;
    assert!(recovered.status.success(), "{recovered:?}");
    assert_eq!(recovered.stdout, second.stdout);

    let changed = observe(3, "checkpoint_changed")?;
    assert_eq!(changed.status.code(), Some(1), "{changed:?}");
    assert!(
        String::from_utf8_lossy(&changed.stderr)
            .contains("review checkpoint changed while the reviewer was running"),
        "{changed:?}"
    );
    let recovered = recover()?;
    assert!(recovered.status.success(), "{recovered:?}");
    let report: Value = serde_json::from_slice(&recovered.stdout)?;
    assert_eq!(report["turn"], 4);
    assert_eq!(report["reviewer_session_id"], "another-reviewer");
    Ok(())
}

#[test]
fn seguimi_restores_the_follower_and_acknowledges_pending_findings_across_processes()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/mcp-seguimi");
    let sync = example.join("sync.luau");
    let delivery = example.join("delivery.luau");
    let (server, command) = due_fixture(root.path(), "seguimi-stdio.luau")?;
    let checkpoint = root.path().join("follower.json");
    for entry in [&sync, &delivery] {
        let check = command().arg("check").arg(entry).output()?;
        assert!(check.status.success(), "{entry:?}: {check:?}");
    }
    let poll = |scenario: Value| -> std::io::Result<_> {
        fs::write(root.path().join("case.json"), scenario.to_string())?;
        command()
            .arg(&sync)
            .arg(&server)
            .arg(root.path())
            .arg("observed-session")
            .arg(&checkpoint)
            .output()
    };
    let deliver = |operation: &str, cursor: Option<&str>| {
        Command::new(FINO)
            .arg(&delivery)
            .arg(operation)
            .arg(&checkpoint)
            .args(cursor)
            .output()
    };
    let pending = || -> Result<Value, Box<dyn std::error::Error>> {
        let output = deliver("pending", None)?;
        assert!(output.status.success(), "{output:?}");
        Ok(serde_json::from_slice(&output.stdout)?)
    };

    let open = poll(json!({"turn":1,"mode":"do_not_launch","history":[[1,"open"]]}))?;
    assert_eq!(open.status.code(), Some(1), "{open:?}");
    assert!(String::from_utf8_lossy(&open.stderr).contains("latest turn completes"));
    assert!(!checkpoint.exists());

    let initial = poll(json!({"turn":1,"mode":"review"}))?;
    assert!(initial.status.success(), "{initial:?}");
    let first = pending()?;
    assert_eq!(first["acknowledged"], 0);
    assert_eq!(first["pending"][0]["id"], 1);
    assert_eq!(first["pending"][0]["turn"], 1);
    assert_eq!(
        pending()?,
        first,
        "reading pending findings advanced delivery"
    );

    // These turns become visible only after the first Fino process exits.
    let mut scenario = json!({
        "window":17, "turn":3, "mode":"wrong_resume", "resume":"review-worker-1",
        "history":[[1,"ended"],[2,"interrupted"],[3,"ended"],[4,"ended"],[5,"open"]],
    });
    let original = fs::read(&checkpoint)?;
    let wrong = poll(scenario.clone())?;
    assert_eq!(wrong.status.code(), Some(1), "{wrong:?}");
    assert!(
        String::from_utf8_lossy(&wrong.stderr).contains("Due did not restore the reviewer session")
    );
    assert_eq!(fs::read(&checkpoint)?, original);

    let waiting = poll(json!({"window":17,"turn":3,"mode":"do_not_launch",
        "history":[[1,"ended"],[2,"open"],[3,"ended"]]}))?;
    assert!(waiting.status.success(), "{waiting:?}");
    assert_eq!(fs::read(&checkpoint)?, original);

    scenario["mode"] = json!("rewritten");
    let rewritten = poll(scenario.clone())?;
    assert_eq!(rewritten.status.code(), Some(1), "{rewritten:?}");
    assert!(String::from_utf8_lossy(&rewritten.stderr).contains("reviewed turn differs"));
    assert_eq!(fs::read(&checkpoint)?, original);

    scenario["mode"] = json!("review");
    let resumed = poll(scenario.clone())?;
    assert!(resumed.status.success(), "{resumed:?}");
    let backlog = pending()?;
    assert_eq!(backlog["pending"][0], first["pending"][0]);
    let third_turn = &backlog["pending"][1];
    assert_eq!(third_turn["id"], 2);
    assert_eq!(third_turn["turn"], 3);

    let ack = deliver("ack", Some("1"))?;
    assert!(ack.status.success(), "{ack:?}");
    assert_eq!(pending()?["pending"], json!([third_turn]));
    let next_bytes = fs::read(&checkpoint)?;
    let duplicate = deliver("ack", Some("1"))?;
    assert!(duplicate.status.success(), "{duplicate:?}");
    assert_eq!(duplicate.stdout, ack.stdout);
    assert_eq!(fs::read(&checkpoint)?, next_bytes);
    let future = deliver("ack", Some("3"))?;
    assert_eq!(future.status.code(), Some(1), "{future:?}");
    assert_eq!(fs::read(&checkpoint)?, next_bytes);

    scenario["turn"] = json!(4);
    let catch_up = poll(scenario.clone())?;
    assert!(catch_up.status.success(), "{catch_up:?}");
    let remaining = pending()?;
    assert_eq!(remaining["acknowledged"], 1);
    assert_eq!(remaining["pending"][0], *third_turn);
    assert_eq!(remaining["pending"][1]["id"], 3);
    assert_eq!(remaining["pending"][1]["turn"], 4);
    let saved = fs::read(&checkpoint)?;
    scenario["mode"] = json!("do_not_launch");
    let idle = poll(scenario.clone())?;
    assert!(idle.status.success(), "{idle:?}");
    assert_eq!(fs::read(&checkpoint)?, saved);

    scenario["history"] = json!([[5, "ended"]]);
    let missing = poll(scenario)?;
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("missing from the recent history window")
    );
    assert_eq!(fs::read(&checkpoint)?, saved);
    Ok(())
}
