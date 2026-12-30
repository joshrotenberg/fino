//! The cookbook scripts in `examples/cookbook`, driven by one manifest per script.
//!
//! `FINO_COOKBOOK=NAME[,NAME]` runs only the named scripts.

#[path = "cookbook/harness.rs"]
mod harness;
#[path = "cookbook/http.rs"]
mod http;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn cookbook() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/cookbook")
}

#[test]
fn every_script_passes_the_checker_and_its_cases() {
    let only = std::env::var("FINO_COOKBOOK").ok();
    let report = harness::run(&cookbook(), only.as_deref());
    println!("{}", report.summary);
    assert!(
        report.failures.is_empty(),
        "\n\n{}\n\n{} failed. Run one script again with\n  \
         FINO_COOKBOOK=NAME cargo test --locked -p fino --features mcp,sqlite --test cookbook every_script\n",
        report.failures.join("\n\n"),
        report.failures.len()
    );
}

fn index(directory: &Path, flags: &[&str]) -> Output {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/cookbook-index.luau");
    Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(script)
        .args(flags)
        .arg(directory)
        .output()
        .unwrap()
}

#[test]
fn the_index_matches_the_scripts() {
    let output = index(&cookbook(), &["--check"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The harness has to fail when a script or its cases are wrong, so each test
/// below breaks one thing in a small cookbook and looks for the report.
mod harness_catches {
    use super::*;

    const SCRIPT: &str = r#"--!strict
-- fino: script
-- Copy a file in capitals.
-- Usage: fino shout.luau FROM TO
-- Replaces: `tr a-z A-Z < FROM > TO`
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)
local from, to = assert(argv[1], "usage: FROM TO"), assert(argv[2], "usage: FROM TO")
fs.write(ctx, to, string.upper(fs.read(ctx, from)))
io.write_line(ctx, "wrote " .. to)
"#;
    const MANIFEST: &str = r#"job = "Files and directories"

[[case]]
name = "copies"
args = ["a.txt", "b.txt"]
files = { "a.txt" = "one\n" }
stdout = "wrote b.txt\n"
after = { "b.txt" = "ONE\n" }

[[case]]
name = "needs arguments"
status = 1
stderr_contains = "usage:"
"#;

    fn failures(script: &str, manifest: Option<&str>) -> String {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("cases")).unwrap();
        fs::write(dir.path().join("shout.luau"), script).unwrap();
        if let Some(manifest) = manifest {
            fs::write(dir.path().join("cases/shout.toml"), manifest).unwrap();
        }
        harness::run(dir.path(), None).failures.join("\n\n")
    }

    /// Runs the working example with one part of its manifest replaced.
    fn with_manifest(from: &str, to: &str) -> String {
        assert!(MANIFEST.contains(from));
        failures(SCRIPT, Some(&MANIFEST.replacen(from, to, 1)))
    }

    fn assert_reports(failures: &str, fragment: &str) {
        assert!(
            failures.contains(fragment),
            "expected {fragment:?} in:\n{failures}"
        );
    }

    #[test]
    fn nothing_in_a_working_example() {
        assert_eq!(failures(SCRIPT, Some(MANIFEST)), "");
    }

    #[test]
    fn wrong_output() {
        let report = with_manifest("stdout = \"wrote b.txt", "stdout = \"wrote c.txt");
        assert_reports(&report, "shout / copies:\nstdout differs");
        assert_reports(&report, "    - wrote c.txt\n    + wrote b.txt");
    }

    #[test]
    fn output_the_case_does_not_mention() {
        let report = with_manifest("stdout = \"wrote b.txt\\n\"\n", "");
        assert_reports(&report, "    + wrote b.txt");
    }

    #[test]
    fn wrong_status() {
        let report = with_manifest("args = [\"a.txt\", \"b.txt\"]", "args = [\"a.txt\"]");
        assert_reports(&report, "exit status: expected 0, got 1");
        assert_reports(&report, "unexpected stderr:");
        let report = failures(
            &SCRIPT.replace(
                "assert(argv[1], \"usage: FROM TO\")",
                "argv[1] or \"a.txt\"",
            ),
            Some(&MANIFEST.replace("status = 1", "args = [\"\", \"b\"]\nstatus = 7")),
        );
        assert_reports(&report, "exit status: expected 7, got 1");
    }

    #[test]
    fn wrong_error_message() {
        let report = with_manifest("\"usage:\"", "\"no such option\"");
        assert_reports(&report, "stderr does not contain \"no such option\"");
    }

    #[test]
    fn wrong_or_unlisted_files() {
        let report = with_manifest("\"ONE\\n\"", "\"TWO\\n\"");
        assert_reports(&report, "b.txt differs");
        assert_reports(&report, "    - TWO\n    + ONE");
        let report = with_manifest("after = { \"b.txt\" = \"ONE\\n\" }", "");
        assert_reports(&report, "b.txt: the script created it");
        let report = with_manifest(
            "args = [\"a.txt\", \"b.txt\"]",
            "args = [\"a.txt\", \"a.txt\"]",
        );
        assert_reports(&report, "a.txt differs");
        assert_reports(&report, "b.txt: missing after the run");
    }

    #[test]
    fn a_missing_manifest_or_case() {
        assert_reports(&failures(SCRIPT, None), "no manifest: add cases/shout.toml");
        let success_only = MANIFEST.split("\n[[case]]\nname = \"needs").next().unwrap();
        assert_reports(
            &failures(SCRIPT, Some(success_only)),
            "no failure case runs on linux",
        );
        let excluded = with_manifest(
            "name = \"copies\"",
            "name = \"copies\"\nplatforms = [\"linux\", \"macos\"]",
        );
        assert_reports(&excluded, "no success case runs on windows");
    }

    #[test]
    fn a_manifest_without_a_script() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("cases")).unwrap();
        fs::write(dir.path().join("cases/gone.toml"), MANIFEST).unwrap();
        let report = harness::run(dir.path(), None).failures.join("\n");
        assert_reports(&report, "there is no gone.luau for it");
    }

    #[test]
    fn a_misspelled_manifest_key() {
        let report = with_manifest("stderr_contains", "stderr_contain");
        assert_reports(&report, "unknown field `stderr_contain`");
    }

    #[test]
    fn a_failing_check() {
        let script = SCRIPT.replace("string.upper(", "string.uper(");
        let report = failures(&script, Some(MANIFEST));
        assert_reports(
            &report,
            "shout / fino check:\nthe strict checker rejected the script",
        );
        let relaxed = SCRIPT.replace("--!strict\n", "");
        assert_reports(
            &failures(&relaxed, Some(MANIFEST)),
            "the first line must be --!strict",
        );
    }

    #[test]
    fn a_script_that_never_ends() {
        let script = SCRIPT.replace("local ctx, argv", "while true do end\nlocal ctx, argv");
        let report = failures(
            &script,
            Some(&MANIFEST.replace("name =", "timeout_s = 1\nname =")),
        );
        assert_reports(&report, "still running after 1 s");
    }

    #[test]
    fn http_requests_the_case_does_not_expect() {
        let script = include_str!("../examples/cookbook/http-fetch.luau");
        let manifest = r#"job = "HTTP and networking"

[[case]]
name = "wrong path"
args = ["{http}/other", "name"]
http = [{ path = "/doc.json", body = '{"name":"fino"}' }]
stdout = "fino\n"

[[case]]
name = "usage"
status = 1
stderr_contains = "usage:"
"#;
        let report = failures(script, Some(manifest));
        assert_reports(&report, "the case has no reply for GET /other");
        assert_reports(&report, "the script never requested GET /doc.json");
    }

    #[test]
    fn a_stale_or_incomplete_index() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("cases")).unwrap();
        fs::write(root.join("shout.luau"), SCRIPT).unwrap();
        fs::write(root.join("cases/shout.toml"), MANIFEST).unwrap();
        let readme = "# Top\n<!-- index:start -->\n<!-- index:end -->\nend\n";
        fs::write(root.join("README.md"), readme).unwrap();
        let error = |flags: &[&str]| {
            let output = index(root, flags);
            assert!(!output.status.success());
            String::from_utf8_lossy(&output.stderr).into_owned()
        };

        assert_reports(&error(&["--check"]), "README.md is out of date");
        assert!(index(root, &[]).status.success());
        assert!(index(root, &["--check"]).status.success());
        let updated = fs::read_to_string(root.join("README.md")).unwrap();
        assert_reports(
            &updated,
            "| [shout](shout.luau) | Copy a file in capitals. | `fino shout.luau FROM TO` | `tr a-z A-Z < FROM > TO` |",
        );
        assert!(updated.ends_with("<!-- index:end -->\nend\n"));

        fs::write(
            root.join("shout.luau"),
            SCRIPT.replace("-- Replaces:", "-- Instead of:"),
        )
        .unwrap();
        assert_reports(
            &error(&[]),
            "shout.luau: the header comment has no \"-- Replaces:",
        );
        fs::write(root.join("shout.luau"), SCRIPT).unwrap();
        let elsewhere = MANIFEST.replace("Files and directories", "Odds and ends");
        fs::write(root.join("cases/shout.toml"), elsewhere).unwrap();
        assert_reports(&error(&[]), "cases/shout.toml: job must be one of");
    }
}
