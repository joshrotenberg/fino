//! `sqlite-counter.luau` against files that a manifest cannot prepare: an older
//! schema, a newer one, and several first runs at the same time.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;

fn run(name: &str, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .arg(super::cookbook().join(name))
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

#[test]
fn sqlite_counter_first_runs_wait_for_each_other_instead_of_failing() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let pragma = |file: &Path, sql: &str| {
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
