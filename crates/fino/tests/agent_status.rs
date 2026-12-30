#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/agent-status")
}

fn fino(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(args)
        .current_dir(example())
        .output()
        .unwrap()
}

/// Runs the scripted program in the hosted terminal and returns the printed lines.
fn host(seconds: &str, mode: &str) -> Vec<String> {
    let output = fino(&["main.luau", seconds, "/bin/sh", "program.sh", mode]);
    assert!(output.status.success(), "{mode}: {output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    stdout.lines().map(str::to_owned).collect()
}

const WORKING: &str = "working\t\t\tReading files";

#[test]
fn example_passes_the_checker_and_its_decoder_tests() {
    for file in ["status.luau", "main.luau", "status.test.luau"] {
        let output = fino(&["check", file]);
        assert!(output.status.success(), "{file}: {output:?}");
    }
    let output = fino(&["test", "status.test.luau"]);
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn reports_arrive_when_the_status_question_is_answered_first() {
    let done = [
        WORKING,
        "working\tbuild\t\t",
        "done\tbuild\t\t",
        "done\t\t\t",
    ];
    assert_eq!(host("20", "done"), done);
    assert_eq!(host("20", "split"), done);
}

#[test]
fn a_blocked_program_is_stopped_with_its_reason() {
    let blocked = [WORKING, "blocked\t\tpermission\tAllow writing?"];
    assert_eq!(host("20", "blocked"), blocked);
}

#[test]
fn a_program_without_status_or_without_an_end_is_named() {
    assert_eq!(host("20", "silent"), ["exited\t3\tno status reported"]);
    assert_eq!(host("2", "stuck"), [WORKING, "timeout\t"]);
}
