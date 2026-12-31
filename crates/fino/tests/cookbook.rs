//! The cookbook scripts in `examples/cookbook`, driven by one manifest per script.
//!
//! `FINO_COOKBOOK=NAME[,NAME]` runs only the named scripts.

#[path = "cookbook/harness.rs"]
mod harness;
#[path = "cookbook/http.rs"]
mod http;
#[cfg(all(unix, feature = "sqlite"))]
#[path = "cookbook/sqlite_counter.rs"]
mod sqlite_counter;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The command that the harness runs. The browser playground has another one.
fn fino() -> String {
    env!("CARGO_BIN_EXE_fino").into()
}

fn feature_enabled(name: &str) -> bool {
    (name == "mcp" && cfg!(feature = "mcp")) || (name == "sqlite" && cfg!(feature = "sqlite"))
}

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
    fn more_on_stderr_than_the_exact_text() {
        let report = with_manifest(
            "stderr_contains = \"usage:\"",
            "stderr = \"usage: FROM TO\\n\"",
        );
        assert_reports(&report, "stderr is not \"usage: FROM TO\\n\"");
        assert_reports(&report, "stack traceback:");
        let script = SCRIPT.replace(
            "assert(argv[1], \"usage: FROM TO\")",
            "argv[1] or require(\"@fino/process\").exit(ctx, 2, \"usage: FROM TO\")",
        );
        let exact = MANIFEST.replace(
            "status = 1\nstderr_contains = \"usage:\"",
            "status = 2\nstderr = \"usage: FROM TO\\n\"",
        );
        assert_eq!(failures(&script, Some(&exact)), "");
        let both = MANIFEST.replace("status = 1", "status = 1\nstderr = \"x\"");
        assert_reports(
            &failures(SCRIPT, Some(&both)),
            "give only one of stderr and stderr_contains",
        );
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
    fn a_verify_command_that_disagrees() {
        let verify = "name = \"copies\"\nverify = { run = [\"{fino}\", \"-e\", \"print('ONE')\"], stdout = \"ONE\\n\" }";
        assert_eq!(with_manifest("name = \"copies\"", verify), "");
        let report = with_manifest(
            "name = \"copies\"",
            &verify.replace("print('ONE')", "print(2)"),
        );
        assert_reports(&report, "verify output differs");
        assert_reports(&report, "    - ONE\n    + 2");
        let report = with_manifest(
            "name = \"copies\"",
            &verify.replace("print('ONE')", "error('no such table')"),
        );
        assert_reports(&report, "verify command [");
        assert_reports(&report, "no such table");
        let report = with_manifest(
            "name = \"copies\"",
            "name = \"copies\"\nverify = { run = [] }",
        );
        assert_reports(&report, "verify needs a command in run");
    }

    #[test]
    fn a_changed_file_that_did_not_change() {
        let after = "after = { \"b.txt\" = \"ONE\\n\" }";
        assert_eq!(with_manifest(after, "changed = [\"b.txt\"]"), "");
        let report = with_manifest(after, "changed = [\"a.txt\", \"b.txt\"]");
        assert_reports(
            &report,
            "a.txt: listed in changed, but the script did not change it",
        );
        let report = with_manifest(after, "changed = [\"b.txt\", \"c.txt\"]");
        assert_reports(&report, "c.txt: the script should have written it");
        let report = with_manifest(after, &format!("changed = [\"b.txt\"]\n{after}"));
        assert_reports(&report, "\"b.txt\" is in changed and also in after");
    }

    #[test]
    fn a_manifest_that_runs_nothing() {
        let job = "job = \"Files and directories\"\n";
        assert_reports(&failures(SCRIPT, Some(job)), "there is no case");
        let on = |platforms: &str| with_manifest(job, &format!("{job}platforms = {platforms}\n"));
        assert_reports(&on("[]"), "platforms is empty");
        assert_reports(&on("[\"windows\"]"), "platforms needs linux or macos");
        let report = with_manifest("name = \"copies\"", "name = \"copies\"\nplatforms = []");
        assert_reports(&report, "case \"copies\": platforms is empty");
    }

    #[test]
    fn a_stub_outside_the_stub_directory() {
        for name in ["../../tool", "a/b", "..", "", "a\\\\b"] {
            let stubs = format!("name = \"copies\"\nstubs = {{ \"{name}\" = \"exit 0\" }}");
            let report = with_manifest("name = \"copies\"", &stubs);
            assert_reports(&report, "is not a plain file name");
        }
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

    #[cfg(unix)]
    fn runs_shell(source: &str, timeout_s: u64) -> String {
        let script = r#"--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)
process.run(ctx, {"sh", "-c", argv[1]}, {stdout = "inherit", stderr = "inherit"})
"#;
        let manifest = format!(
            "job = \"System\"\nnever_fails = \"test\"\n[[case]]\nname = \"runs\"\n\
             args = [\"{source}\"]\ntimeout_s = {timeout_s}\n"
        );
        failures(script, Some(&manifest))
    }

    /// Before the limit covered the whole process tree, this waited for the sleep.
    #[cfg(unix)]
    #[test]
    fn a_child_process_that_never_ends() {
        let started = std::time::Instant::now();
        let report = runs_shell("sleep 40 & wait", 1);
        assert_reports(&report, "still running after 1 s");
        // Every process is gone, so nothing holds the output.
        assert!(!report.contains("still holds the output"), "{report}");
        assert!(started.elapsed().as_secs() < 30);
    }

    #[cfg(unix)]
    #[test]
    fn a_process_left_behind() {
        let started = std::time::Instant::now();
        let report = runs_shell("sleep 10 &", 20);
        assert_reports(&report, "a process it started still holds the output open");
        assert!(started.elapsed().as_secs() < 30);
    }

    #[cfg(unix)]
    #[test]
    fn a_setup_command_that_never_ends() {
        let started = std::time::Instant::now();
        let report = with_manifest(
            "name = \"copies\"",
            "name = \"copies\"\ntimeout_s = 1\nsetup = [[\"sleep\", \"40\"]]",
        );
        assert_reports(
            &report,
            "setup command [\"sleep\", \"40\"] was still running after 1 s",
        );
        assert!(started.elapsed().as_secs() < 30);
    }

    #[test]
    fn a_closed_port_that_something_listens_on() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = listener.local_addr().unwrap().port();
        assert_eq!(harness::closed_port([busy]), None);
        assert_eq!(harness::closed_port([busy, 1]), Some(1));
    }

    /// The MCP server commands need Unix, so the harness skips mcp-tool on Windows.
    #[cfg(all(feature = "mcp", unix))]
    #[test]
    fn an_mcp_reply_after_the_expected_one() {
        let extra = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"word_count","arguments":{}}}"#;
        let manifest = include_str!("../examples/cookbook/cases/mcp-tool.toml")
            .replace("\r\n", "\n")
            .replace("}}}\n\"\"\"", &format!("}}}}}}\n{extra}\n\"\"\""));
        assert_eq!(manifest.matches(extra).count(), 2);
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("cases")).unwrap();
        let script = include_str!("../examples/cookbook/mcp-tool.luau");
        fs::write(dir.path().join("mcp-tool.luau"), script).unwrap();
        fs::write(dir.path().join("cases/mcp-tool.toml"), manifest).unwrap();
        let report = harness::run(dir.path(), None).failures.join("\n\n");
        for case in ["answers a call", "rejects a call without text"] {
            assert_reports(
                &report,
                &format!("mcp-tool / {case}:\nstdout does not match"),
            );
        }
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
status = 2
stderr = "usage: http-fetch.luau URL FIELD\n"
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
