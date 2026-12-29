#![cfg(unix)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::thread;

const FINO: &str = env!("CARGO_BIN_EXE_fino");

fn script(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples/cookbook")
        .join(name)
}

fn check(name: &str, flags: &[&str]) {
    let output = Command::new(FINO)
        .args(flags)
        .arg("check")
        .arg(script(name))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run(name: &str, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(FINO)
        .arg(script(name))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn stdout(name: &str, args: &[&str], input: &str) -> String {
    let output = run(name, args, input);
    assert!(
        output.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn every_script_passes_the_strict_checker() {
    for name in [
        "config-edit.luau",
        "csv-group.luau",
        "dir-summary.luau",
        "flags.luau",
        "git-log.luau",
        "http-fetch.luau",
        "json-reshape.luau",
        "pipeline.luau",
    ] {
        check(name, &[]);
    }
    #[cfg(feature = "sqlite")]
    check("sqlite-counter.luau", &[]);
    #[cfg(feature = "mcp")]
    check("mcp-tool.luau", &["--mcp"]);
}

#[test]
fn git_log_reports_commits_as_json() {
    let repo = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .current_dir(repo.path())
            .args(["-c", "user.name=Cook", "-c", "user.email=cook@example.com"])
            .args(args)
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init", "--quiet"]);
    git(&["commit", "--quiet", "--allow-empty", "-m", "first"]);
    git(&["commit", "--quiet", "--allow-empty", "-m", "second"]);

    let output = Command::new(FINO)
        .current_dir(repo.path())
        .arg(script("git-log.luau"))
        .arg("1")
        .output()
        .unwrap();
    assert!(output.status.success());
    let commits: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(commits.as_array().unwrap().len(), 1);
    assert_eq!(commits[0]["author"], "Cook");
    assert_eq!(commits[0]["subject"], "second");
}

#[test]
fn json_reshape_keeps_the_named_fields() {
    let text = stdout(
        "json-reshape.luau",
        &["a", "c"],
        r#"[{"a":1,"b":2,"c":null},{"a":3}]"#,
    );
    let rows: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(rows, serde_json::json!([{"a": 1, "c": null}, {"a": 3}]));
}

#[test]
fn dir_summary_totals_sizes_by_extension() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("nested")).unwrap();
    fs::write(dir.path().join("a.txt"), "12345").unwrap();
    fs::write(dir.path().join("nested/b.txt"), "678").unwrap();
    fs::write(dir.path().join("README"), "1").unwrap();
    let text = stdout("dir-summary.luau", &[dir.path().to_str().unwrap()], "");
    assert_eq!(
        text,
        "(none)        1 files        1 bytes\ntxt           2 files        8 bytes\n"
    );
}

#[test]
fn flags_parses_options_and_reports_usage() {
    assert_eq!(
        stdout("flags.luau", &["--shout", "--times", "2", "fino"], ""),
        "HELLO, FINO\nHELLO, FINO\n"
    );
    assert!(stdout("flags.luau", &["--help"], "").starts_with("usage:"));
    let failure = run("flags.luau", &["--bogus", "fino"], "");
    assert_eq!(failure.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&failure.stderr).contains("unknown option --bogus"));
}

#[test]
fn http_fetch_prints_one_field_and_rejects_other_statuses() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        for (status, body) in [("200 OK", r#"{"name":"fino"}"#), ("404 Not Found", "{}")] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            let length = body.len();
            write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
            )
            .unwrap();
        }
    });
    let url = format!("http://{address}/doc.json");
    assert_eq!(stdout("http-fetch.luau", &[&url, "name"], ""), "fino\n");
    let failure = run("http-fetch.luau", &[&url, "name"], "");
    assert_eq!(failure.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&failure.stderr).contains("returned 404"));
    server.join().unwrap();
}

#[test]
fn config_edit_bumps_the_build_number_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.toml");
    fs::write(&file, "name = \"demo\"\nbuild = 41\n").unwrap();
    let text = stdout("config-edit.luau", &[file.to_str().unwrap()], "");
    assert!(text.ends_with(": build 42\n"));
    let written = fs::read_to_string(&file).unwrap();
    assert!(written.contains("build = 42"));
    assert!(written.contains("name = \"demo\""));
}

#[test]
fn pipeline_counts_unique_words() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("words.txt");
    fs::write(&file, "a b a\nc  b\n").unwrap();
    assert_eq!(
        stdout("pipeline.luau", &[file.to_str().unwrap()], ""),
        "3 unique words\n"
    );
}

#[test]
fn csv_group_totals_a_column_per_group() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("prices.csv");
    fs::write(&file, "kind,price\ntea,7\ncoffee,4\ntea,2.5\n").unwrap();
    assert_eq!(
        stdout(
            "csv-group.luau",
            &[file.to_str().unwrap(), "kind", "price"],
            ""
        ),
        "coffee       4\ntea          9.5\n"
    );
}

#[cfg(feature = "sqlite")]
#[test]
fn sqlite_counter_keeps_its_count_between_runs() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("visits.db");
    let database = database.to_str().unwrap();
    assert_eq!(
        stdout("sqlite-counter.luau", &[database, "ada"], ""),
        "ada: 1\n"
    );
    assert_eq!(
        stdout("sqlite-counter.luau", &[database, "ada"], ""),
        "ada: 2\n"
    );
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_tool_answers_a_call_over_stdio() {
    let requests = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"cookbook","version":"0"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"word_count","arguments":{"text":"a b  c"}}}"#,
        "\n",
    );
    let tool = script("mcp-tool.luau");
    let mut child = Command::new(FINO)
        .args(["--mcp", "mcp", "serve", "--root"])
        .arg(tool.parent().unwrap())
        .arg(&tool)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(requests.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let reply: serde_json::Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    assert_eq!(reply["id"], 2);
    assert_eq!(reply["result"]["structuredContent"]["words"], 3);
}
