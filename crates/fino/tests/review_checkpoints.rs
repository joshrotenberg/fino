use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

#[test]
fn saved_turn_reports_can_be_recovered_delivered_and_acknowledged()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/review-checkpoints");
    let cli = |entry: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fino"));
        command.current_dir(root.path()).arg(examples.join(entry));
        command
    };
    let report = root.path().join("report.json");
    let state = root.path().join("follower.json");
    let import = || {
        cli("import.luau")
            .args(["workspace", "report.json", "follower.json"])
            .output()
    };
    let pending = || -> Result<Value, Box<dyn std::error::Error>> {
        let output = cli("delivery.luau")
            .args(["pending", "follower.json"])
            .output()?;
        assert!(output.status.success(), "{output:?}");
        Ok(serde_json::from_slice(&output.stdout)?)
    };

    let mut turn = json!({
        "version":1, "turn":1, "session_id":"observed", "reviewer":"codex", "reviewer_session_id":"reviewer",
        "findings":[{"severity":"high", "title":"Wrong total", "detail":"Expected 42", "evidence":"sum.luau:7"}]
    });
    fs::write(&report, serde_json::to_vec(&turn)?)?;
    let recovered = cli("recover.luau").arg(&report).output()?;
    assert!(recovered.status.success(), "{recovered:?}");
    assert_eq!(serde_json::from_slice::<Value>(&recovered.stdout)?, turn);

    let first = import()?;
    assert!(first.status.success(), "{first:?}");
    let original = fs::read(&state)?;
    assert!(!import()?.status.success());
    assert_eq!(fs::read(&state)?, original);
    turn["turn"] = json!(3);
    turn["reviewer_session_id"] = json!("another-reviewer");
    fs::write(&report, serde_json::to_vec(&turn)?)?;
    assert!(!import()?.status.success());
    assert_eq!(fs::read(&state)?, original);

    turn["reviewer_session_id"] = json!("reviewer");
    fs::write(&report, serde_json::to_vec(&turn)?)?;
    let third = import()?;
    assert!(third.status.success(), "{third:?}");
    let before = pending()?;
    assert_eq!(before["pending"].as_array().unwrap().len(), 2);
    assert_eq!(
        before["pending"][1],
        json!({"id":2,"turn":3,"finding":turn["findings"][0]})
    );
    let ack = |cursor| {
        cli("delivery.luau")
            .args(["ack", "follower.json", cursor])
            .output()
    };
    let first_ack = ack("1")?;
    assert!(first_ack.status.success(), "{first_ack:?}");
    assert_eq!(pending()?["pending"], json!([before["pending"][1]]));
    let acknowledged = fs::read(&state)?;
    assert!(ack("1")?.status.success());
    assert!(!ack("3")?.status.success());
    assert_eq!(fs::read(&state)?, acknowledged);
    turn["turn"] = json!(9_007_199_254_740_992_u64);
    fs::write(&report, serde_json::to_vec(&turn)?)?;
    let invalid_turn = import()?;
    assert!(!invalid_turn.status.success());
    assert!(
        String::from_utf8_lossy(&invalid_turn.stderr)
            .contains("number with no fractional part is outside the safe JSON integer range")
    );
    assert_eq!(fs::read(&state)?, acknowledged);

    turn["turn"] = json!(9_007_199_254_740_991_u64);
    fs::write(&report, serde_json::to_vec(&turn)?)?;
    assert!(import()?.status.success());
    assert_eq!(
        pending()?["pending"][1]["turn"].as_f64(),
        turn["turn"].as_f64()
    );
    Ok(())
}
