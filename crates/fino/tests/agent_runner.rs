#![cfg(unix)]

use std::{path::Path, process::Command};

/// The rest of `verify.luau` waits for deadlines and is run by hand. This part has none.
#[test]
fn the_runner_passes_safe_arguments_and_a_filtered_environment() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/agent-runner");
    let output = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(example.join("verify.luau"))
        .arg(env!("CARGO_BIN_EXE_fino"))
        .arg(&example)
        .arg("access")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "agent runner access fixtures passed\n"
    );
}
