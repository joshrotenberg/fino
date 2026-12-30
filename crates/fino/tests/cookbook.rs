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
    // A script that rejects its arguments can exit before reading stdin.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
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
    let isolate = |command: &mut Command| {
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        command
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(repo.path());
    };
    let git = |args: &[&str]| {
        let mut command = Command::new("git");
        isolate(&mut command);
        let status = command
            .args(["-c", "user.name=Cook", "-c", "user.email=cook@example.com"])
            .args(args)
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init", "--quiet"]);
    git(&["commit", "--quiet", "--allow-empty", "-m", "first"]);
    git(&["commit", "--quiet", "--allow-empty", "-m", "tabbed\tsecond"]);

    let mut command = Command::new(FINO);
    isolate(&mut command);
    let output = command
        .arg(script("git-log.luau"))
        .arg("1")
        .output()
        .unwrap();
    assert!(output.status.success());
    for count in ["0", "1.5", "1e999", "x"] {
        let mut command = Command::new(FINO);
        isolate(&mut command);
        let failure = command
            .arg(script("git-log.luau"))
            .arg(count)
            .output()
            .unwrap();
        assert_eq!(failure.status.code(), Some(1), "{count}");
        assert!(failure.stdout.is_empty(), "{count}");
    }
    let commits: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(commits.as_array().unwrap().len(), 1);
    assert_eq!(commits[0]["author"], "Cook");
    assert_eq!(commits[0]["subject"], "tabbed\tsecond");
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
    let failure = run("json-reshape.luau", &[], "");
    assert_eq!(failure.status.code(), Some(1));
    assert!(failure.stdout.is_empty());
    for invalid in [r#"[{"a":1},[]]"#, r#"[{"a":1},2]"#, r#"{"a":1}"#] {
        let failure = run("json-reshape.luau", &["a"], invalid);
        assert_eq!(failure.status.code(), Some(1), "{invalid}");
        assert!(failure.stdout.is_empty(), "{invalid}");
    }
}

#[test]
fn dir_summary_totals_sizes_by_extension() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("nested")).unwrap();
    fs::write(dir.path().join("a.txt"), "12345").unwrap();
    fs::write(dir.path().join("nested/b.txt"), "678").unwrap();
    fs::write(dir.path().join("README"), "1").unwrap();
    fs::write(dir.path().join("report.(none)"), "22").unwrap();
    let text = stdout("dir-summary.luau", &[dir.path().to_str().unwrap()], "");
    assert_eq!(
        text,
        "(none)        1 files        1 bytes\n.(none)       1 files        2 bytes\n.txt          2 files        8 bytes\n"
    );
}

#[test]
fn flags_parses_options_and_reports_usage() {
    assert_eq!(
        stdout("flags.luau", &["--shout", "--times", "2", "fino"], ""),
        "HELLO, FINO\nHELLO, FINO\n"
    );
    assert!(stdout("flags.luau", &["--help"], "").starts_with("usage:"));
    for count in ["-1", "1.5", "1e999", "many"] {
        let failure = run("flags.luau", &["--times", count, "fino"], "");
        assert_eq!(failure.status.code(), Some(1), "{count}");
        assert!(failure.stdout.is_empty(), "{count}");
    }
    let failure = run("flags.luau", &["--bogus", "fino"], "");
    assert_eq!(failure.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&failure.stderr).contains("unknown option --bogus"));
}

#[test]
fn http_fetch_prints_one_field_and_rejects_other_statuses() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        for (status, body) in [
            ("200 OK", r#"{"name":"fino","tags":["a",null]}"#),
            ("200 OK", r#"{"name":"fino","tags":["a",null]}"#),
            ("200 OK", "{}"),
            ("404 Not Found", "{}"),
        ] {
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
    assert_eq!(
        stdout("http-fetch.luau", &[&url, "tags"], ""),
        "[\"a\",null]\n"
    );
    let absent = run("http-fetch.luau", &[&url, "name"], "");
    assert_eq!(absent.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&absent.stderr).contains("no field"));
    let failure = run("http-fetch.luau", &[&url, "name"], "");
    assert_eq!(failure.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&failure.stderr).contains("returned 404"));
    server.join().unwrap();
}

#[test]
fn config_edit_bumps_the_build_number_and_keeps_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.toml");
    let path = file.to_str().unwrap();
    let before = "# app settings\nname = \"demo\"\nbuild = 41 # bumped by CI\nrelease = 2026-01-01\n\n[owner]\nbuild = 41\n";
    fs::write(&file, before).unwrap();
    let text = stdout("config-edit.luau", &[path], "");
    assert!(text.ends_with(": build 42\n"));
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        before.replacen("build = 41", "build = 42", 1)
    );

    let nested = "matrix = [\n  [1, 2],\n]\nnote = '''\n[owner]\nbuild = 7\n'''\nbuild = 7\n";
    fs::write(&file, nested).unwrap();
    stdout("config-edit.luau", &[path], "");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        nested.replace("'''\nbuild = 7", "'''\nbuild = 8")
    );

    for rejected in [
        "build = 1.5\n",
        "build = 1.0\n",
        "name = \"demo\"\n",
        "build = 0x10\n",
    ] {
        fs::write(&file, rejected).unwrap();
        let failure = run("config-edit.luau", &[path], "");
        assert_eq!(failure.status.code(), Some(1), "{rejected}");
        assert_eq!(fs::read_to_string(&file).unwrap(), rejected);
    }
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
    fs::write(&file, "  a b a\n").unwrap();
    assert_eq!(
        stdout("pipeline.luau", &[file.to_str().unwrap()], ""),
        "2 unique words\n"
    );
    let rejected = run("pipeline.luau", &[dir.path().to_str().unwrap()], "");
    assert_eq!(rejected.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("not a regular file"));
    fs::write(&file, " \n\n").unwrap();
    assert_eq!(
        stdout("pipeline.luau", &[file.to_str().unwrap()], ""),
        "0 unique words\n"
    );
}

#[test]
fn csv_group_totals_a_column_per_group() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("prices.csv");
    fs::write(&file, "kind,price\ntea,7\ncoffee,1234567\ntea,2.5\n").unwrap();
    assert_eq!(
        stdout(
            "csv-group.luau",
            &[file.to_str().unwrap(), "kind", "price"],
            ""
        ),
        "coffee       1234567\ntea          9.5\n"
    );
    for rejected in [
        "tea,1e999\n",
        "tea,1e308\ntea,1e308\n",
        "coffee,7\ntea,nan\n",
        "coffee,7\ntea\n",
    ] {
        fs::write(&file, format!("kind,price\n{rejected}")).unwrap();
        let failure = run(
            "csv-group.luau",
            &[file.to_str().unwrap(), "kind", "price"],
            "",
        );
        assert_eq!(failure.status.code(), Some(1), "{rejected}");
        assert!(failure.stdout.is_empty(), "{rejected}");
    }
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
    let file = rusqlite::Connection::open(database).unwrap();
    let pragma = |sql: &str| file.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(pragma("PRAGMA user_version"), 2);
    assert_eq!(pragma("SELECT count(*) FROM runs"), 2);

    // A file from the script before it kept a version migrates in place.
    let older = dir.path().join("older.db");
    rusqlite::Connection::open(&older)
        .unwrap()
        .execute_batch(
            "CREATE TABLE visits (name TEXT PRIMARY KEY, count INTEGER NOT NULL);
             INSERT INTO visits VALUES ('ada', 41)",
        )
        .unwrap();
    let older = older.to_str().unwrap();
    assert_eq!(
        stdout("sqlite-counter.luau", &[older, "ada"], ""),
        "ada: 42\n"
    );

    // A file from a newer release is refused and left alone.
    file.execute_batch("PRAGMA user_version = 3").unwrap();
    let refused = run("sqlite-counter.luau", &[database, "ada"], "");
    assert!(!refused.status.success());
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.contains("has schema version 3, newer than this script"),
        "{stderr}"
    );
    assert_eq!(pragma("SELECT count FROM visits WHERE name = 'ada'"), 2);

    // A newer release may have dropped a table this script knows. The refusal
    // must not bring it back.
    let newer = dir.path().join("newer.db");
    let newer_file = rusqlite::Connection::open(&newer).unwrap();
    newer_file
        .execute_batch("CREATE TABLE totals (n INTEGER); PRAGMA user_version = 3")
        .unwrap();
    let refused = run("sqlite-counter.luau", &[newer.to_str().unwrap(), "ada"], "");
    assert!(!refused.status.success());
    let tables: String = newer_file
        .query_row("SELECT group_concat(name) FROM sqlite_schema", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(tables, "totals");
}

#[cfg(feature = "sqlite")]
#[test]
fn sqlite_counter_first_runs_wait_for_each_other_instead_of_failing() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let pragma = |file: &std::path::Path, sql: &str| {
        rusqlite::Connection::open(file)
            .unwrap()
            .query_row(sql, [], |row| row.get::<_, i64>(0))
            .unwrap()
    };
    // Another first run is in the middle of its migration and holds the write
    // lock. On the second pass the file is already migrated.
    for migrated in [false, true] {
        let file = dir.path().join(format!("held-{migrated}.db"));
        if migrated {
            assert_eq!(
                stdout("sqlite-counter.luau", &[file.to_str().unwrap(), "ada"], ""),
                "ada: 1\n"
            );
        }
        let holder = rusqlite::Connection::open(&file).unwrap();
        holder
            .execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS visits (name TEXT PRIMARY KEY, count INTEGER NOT NULL);
                 CREATE TABLE IF NOT EXISTS runs (at TEXT NOT NULL);
                 INSERT INTO runs VALUES ('held');
                 PRAGMA user_version = 2",
            )
            .unwrap();
        let released = thread::spawn(move || {
            thread::sleep(Duration::from_millis(400));
            holder.execute_batch("COMMIT").unwrap();
        });
        let started = Instant::now();
        let output = run(
            "sqlite-counter.luau",
            &[file.to_str().unwrap(), "grace"],
            "",
        );
        let waited = started.elapsed();
        released.join().unwrap();
        assert!(
            output.status.success(),
            "migrated {migrated}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout), "grace: 1\n");
        assert!(waited >= Duration::from_millis(200), "{waited:?}");
        assert_eq!(pragma(&file, "PRAGMA user_version"), 2);
    }

    // Several first runs start together on a file that does not exist yet.
    for journal in ["DELETE", "WAL"] {
        let file = dir.path().join(format!("together-{journal}.db"));
        rusqlite::Connection::open(&file)
            .unwrap()
            .pragma_update(None, "journal_mode", journal)
            .unwrap();
        let runs: Vec<_> = (0..6)
            .map(|_| {
                let file = file.to_str().unwrap().to_owned();
                thread::spawn(move || run("sqlite-counter.luau", &[&file, "ada"], ""))
            })
            .collect();
        for started in runs {
            let output = started.join().unwrap();
            assert!(
                output.status.success(),
                "{journal}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        assert_eq!(pragma(&file, "PRAGMA user_version"), 2, "{journal}");
        assert_eq!(
            pragma(&file, "SELECT count FROM visits WHERE name = 'ada'"),
            6,
            "{journal}"
        );
        assert_eq!(pragma(&file, "SELECT count(*) FROM runs"), 6, "{journal}");
    }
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
