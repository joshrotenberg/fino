#![cfg(feature = "sqlite")]

use std::{
    path::Path,
    process::Command,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use fino::{
    InterruptHandle, load_module,
    mlua::{Function, Lua, Value},
    sqlite::{self, Connection},
};

/// `print` in a file run writes CRLF on Windows, like Luau's native print
/// (#213). Compare against LF there. `-i` and `-e` runs write LF everywhere,
/// so compare their output exactly.
fn lf(stdout: &[u8]) -> Vec<u8> {
    if cfg!(windows) {
        String::from_utf8_lossy(stdout)
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        stdout.to_vec()
    }
}

const FINO: &str = env!("CARGO_BIN_EXE_fino");
const REPORT: &str = "bound NULL, BLOB and int64; committed 1; rolled back 2";

fn fixture() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/sqlite.luau")
}

fn stored_rows(path: &Path) -> rusqlite::Result<i64> {
    Connection::open(path)?.query_row("SELECT count(*) FROM entries", [], |row| row.get(0))
}

#[test]
fn bundled_cli_checks_and_runs_the_same_sqlite_script_on_memory_and_disk()
-> Result<(), Box<dyn std::error::Error>> {
    let file = fixture();
    let root = tempfile::tempdir()?;
    let disk = root.path().join("cli.sqlite3");
    let checked = Command::new(FINO).arg("check").arg(&file).output()?;
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    for path in [Path::new(":memory:"), disk.as_path()] {
        let output = Command::new(FINO).arg(&file).arg(path).output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), REPORT);
    }
    assert_eq!(stored_rows(&disk)?, 2);
    Ok(())
}

#[test]
fn rust_host_can_transfer_one_connection_without_granting_a_file_opener()
-> Result<(), Box<dyn std::error::Error>> {
    let lua = Lua::new();
    let module = load_module(&lua, &fixture())?;
    let exercise: Function = module.raw_get("exercise")?;
    let context = fino::standard_context(&lua, Default::default())?;
    assert!(context.raw_get::<Value>("sqlite")?.is_nil());
    let main: Function = module.raw_get("main")?;
    let error = main.call::<()>((context, lua.create_table()?)).unwrap_err();
    assert!(error.to_string().contains("host does not provide SQLite"));
    let root = tempfile::tempdir()?;
    let disk = root.path().join("host.sqlite3");
    let copy = root.path().join("copy.sqlite3");
    let blocked = lua
        .load(
            r#"
        local db, path = ...
        local function rejected(sql, reason)
            local ok, failure = pcall(function() db:execute(sql, {path}) end)
            assert(not ok and string.find(tostring(failure), reason, 1, true), tostring(failure))
        end
        rejected("VACUUM INTO ?", "VACUUM is reserved")
        rejected("\u{feff}; -- note\n/* note */ vAcUuM main INTO ?", "VACUUM is reserved")
        rejected("ATTACH DATABASE ? AS extra", "not authorized")
    "#,
        )
        .into_function()?;
    for connection in [Connection::open_in_memory()?, Connection::open(&disk)?] {
        connection.execute("CREATE TABLE host_table (note TEXT)", [])?;
        let report = sqlite::with_connection(&lua, connection, |db| {
            blocked.call::<()>((db.clone(), copy.to_str()))?;
            exercise.call::<String>(db)
        })?;
        assert_eq!(report, REPORT);
        assert!(!copy.exists());
    }
    assert_eq!(stored_rows(&disk)?, 2);
    assert_eq!(
        Connection::open(disk)?.query_row("SELECT count(*) FROM host_table", [], |row| row
            .get::<_, i64>(0))?,
        0
    );
    Ok(())
}

#[test]
fn read_only_opener_reads_existing_rows_and_cannot_create_or_update_a_database()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = root.path().join("existing.sqlite3");
    let missing = root.path().join("missing.sqlite3");
    Connection::open(&disk)?
        .execute_batch("CREATE TABLE entries(value); INSERT INTO entries VALUES(7)")?;
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, Default::default())?;
    sqlite::install(&lua, &ctx)?;
    lua.load(
        r#"
        local ctx, path, missing = ...
        local open = ctx.sqlite.with_read_only
        open(path, function(db)
            assert(db:query("SELECT value FROM entries").rows[1][1] == 7)
            assert(db.execute == nil and db.transaction == nil and db.execute_many == nil)
            assert(not pcall(function() db:query("CREATE TEMP TABLE unexpected(x)") end))
            for _, sql in {"DELETE FROM entries RETURNING value", "DELETE FROM entries"} do
                local ok, err = pcall(function() db:query(sql) end)
                assert(not ok and string.find(tostring(err), "on a read-only connection", 1, true), tostring(err))
            end
        end)
        assert(not pcall(open, missing, function() end))
    "#,
    )
    .call::<()>((ctx, disk.to_str().unwrap(), missing.to_str().unwrap()))?;
    assert!(!missing.exists());
    assert_eq!(stored_rows(&disk)?, 1);
    Ok(())
}

#[test]
fn an_embedded_deadline_cancels_a_busy_query_and_rolls_back_the_file()
-> Result<(), Box<dyn std::error::Error>> {
    let lua = Lua::new();
    let root = tempfile::tempdir()?;
    let disk = root.path().join("deadline.sqlite3");
    let connection = Connection::open(&disk)?;
    connection.execute("CREATE TABLE entries (value INTEGER)", [])?;
    let work = lua.load(r#"
        local db = ...
        db:transaction(function(tx)
            tx:execute("INSERT INTO entries VALUES (1)")
            tx:query("WITH RECURSIVE n(x) AS (VALUES (0) UNION ALL SELECT x+1 FROM n WHERE x<1000000000) SELECT sum(x) FROM n")
        end)
    "#).into_function()?;
    let interrupt = InterruptHandle::default();
    let result = sqlite::with_connection(&lua, connection, |db| {
        interrupt.run_until(Instant::now() + Duration::from_millis(50), || {
            work.call::<()>(db)
        })
    });
    assert!(
        result
            .unwrap_err()
            .downcast_ref::<fino::DeadlineExceeded>()
            .is_some()
    );
    assert_eq!(stored_rows(&disk)?, 0);
    Ok(())
}

#[test]
fn sqlite_agent_journal_rolls_back_a_failed_page_and_resumes_in_a_new_process()
-> Result<(), Box<dyn std::error::Error>> {
    let entry = fixture().with_file_name("sqlite-agent-journal.luau");
    let checked = Command::new(FINO).arg("check").arg(&entry).output()?;
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );

    let root = tempfile::tempdir()?;
    let disk = root.path().join("journal.sqlite3");
    let run = |mode| Command::new(FINO).arg(&entry).arg(mode).arg(&disk).output();
    let expect = |mode, expected: &str| -> std::io::Result<()> {
        let output = run(mode)?;
        assert!(
            output.status.success(),
            "{mode}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&lf(&output.stdout)).trim_end(),
            expected
        );
        Ok(())
    };

    expect("seed", "saved cursor 2 from 0")?;
    let failed = run("fail")?;
    assert!(!failed.status.success());
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(
        stderr.contains("UNIQUE constraint failed: events.run_id, events.sequence"),
        "{stderr}"
    );
    expect("replay", "cursor 2 running\n1 started\n2 text planning")?;
    expect("resume", "saved cursor 4 from 2")?;
    expect("resume", "no new events after cursor 4")?;
    expect(
        "replay",
        "cursor 4 succeeded\n1 started\n2 text planning\n3 text resumed\n4 finished succeeded",
    )?;
    Ok(())
}

#[test]
fn sqlite_agent_journal_recovers_multiple_provider_pages() -> Result<(), Box<dyn std::error::Error>>
{
    let entry = fixture().with_file_name("sqlite-agent-journal-pagination.luau");
    let checked = Command::new(FINO).arg("check").arg(&entry).output()?;
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let root = tempfile::tempdir()?;
    for (seed, scenario) in [("seed", "paged"), ("seed", "active"), ("legacy", "older")] {
        let disk = root.path().join(format!("{scenario}.sqlite3"));
        for (mode, interruption) in [
            (seed, None),
            ("interrupt", Some("command")),
            ("interrupt-empty", Some("empty")),
            ("resume", None),
            ("retry", None),
        ] {
            let output = Command::new(FINO)
                .arg(&entry)
                .arg(&disk)
                .args([mode, scenario])
                .output()?;
            let stderr = String::from_utf8_lossy(&output.stderr);
            if let Some(checkpoint) = interruption {
                assert!(!output.status.success());
                let expected = format!("injected interruption after {checkpoint} checkpoint");
                assert!(stderr.contains(&expected), "{stderr}");
            } else {
                assert!(output.status.success(), "{scenario} {mode}: {stderr}");
            }
        }
    }
    Ok(())
}

fn initialize_live_journal(disk: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let lua = Lua::new();
    let store = load_module(
        &lua,
        &fixture().with_file_name("sqlite-agent-journal-store.luau"),
    )?;
    let initialize: Function = store.raw_get("initialize")?;
    sqlite::with_connection(&lua, Connection::open(disk)?, |db| {
        initialize.call::<()>(db)
    })?;
    Ok(())
}

#[test]
fn live_journal_replays_full_payloads_offline_in_turn_and_item_order()
-> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{Value as Json, json};

    let root = tempfile::tempdir()?;
    let disk = root.path().join("journal.sqlite3");
    initialize_live_journal(&disk)?;

    let user = json!({"id": "user", "type": "userMessage",
        "content": [{"type": "text", "text": "run the command", "text_elements": []}]});
    let command = json!({"id": "cmd", "type": "commandExecution", "exitCode": 7,
        "aggregatedOutput": "first line\nsecond line", "processId": null});
    let reply = json!({"id": "reply", "type": "agentMessage", "text": "done"});
    {
        let db = Connection::open(&disk)?;
        db.execute(
            "INSERT INTO runs VALUES ('second', 2, 'reply'), ('first', 1, 'cmd')",
            [],
        )?;
        for (turn, position, item) in [
            ("second", 1, &reply),
            ("first", 2, &command),
            ("first", 1, &user),
        ] {
            db.execute(
                "INSERT INTO events (run_id, item_id, position, kind, text, payload) VALUES (?, ?, ?, ?, ?, ?)",
                rusqlite::params![turn, item["id"].as_str(), position, item["type"].as_str(), item["text"].as_str(), serde_json::to_string_pretty(item)?],
            )?;
        }
    }
    let output = Command::new(FINO)
        .arg(fixture().with_file_name("sqlite-agent-journal-live.luau"))
        .arg("replay")
        .arg(&disk)
        .env("PATH", "")
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let rows: Vec<Json> = std::str::from_utf8(&output.stdout)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    let absent = json!({"kind": "null"});
    assert_eq!(
        rows,
        [
            json!([1, 1, "user", "userMessage", absent, user]),
            json!([1, 2, "cmd", "commandExecution", absent, command]),
            json!([2, 1, "reply", "agentMessage", "done", reply]),
        ]
    );
    Ok(())
}

#[test]
fn offline_replay_accepts_items_at_the_json_depth_and_byte_limits()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = root.path().join("limits.sqlite3");
    initialize_live_journal(&disk)?;
    let mut deep = r#"{"id":"deep","type":"commandExecution","body":"#.to_owned();
    deep.push_str(&"[".repeat(126));
    deep.push('0');
    deep.push_str(&"]".repeat(126));
    deep.push('}');
    let prefix = r#"{"id":"large","type":"commandExecution","out":""#;
    let mut large = prefix.to_owned();
    large.push_str(&"x".repeat(16 * 1024 * 1024 - prefix.len() - 2));
    large.push_str(r#""}"#);
    {
        let db = Connection::open(&disk)?;
        db.execute("INSERT INTO runs VALUES ('turn', 1, 'large')", [])?;
        for (pos, id, payload) in [(1, "deep", &deep), (2, "large", &large)] {
            db.execute(
                "INSERT INTO events VALUES ('turn', ?, ?, 'commandExecution', NULL, ?)",
                rusqlite::params![id, pos, payload],
            )?;
        }
    }
    let replay = || {
        Command::new(FINO)
            .arg(fixture().with_file_name("sqlite-agent-journal-live.luau"))
            .arg("replay")
            .arg(&disk)
            .output()
    };
    let output = replay()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut rows = std::str::from_utf8(&output.stdout)?.lines();
    for (pos, id, payload) in [(1, "deep", &deep), (2, "large", &large)] {
        let prefix = format!(r#"[1,{pos},"{id}","commandExecution",{{"kind":"null"}},"#);
        let row = rows.next().expect("missing replay item");
        let actual = row
            .strip_prefix(&prefix)
            .and_then(|s| s.strip_suffix(']'))
            .expect("invalid replay row");
        assert!(
            serde_json::from_str::<serde_json::Value>(actual)?
                == serde_json::from_str::<serde_json::Value>(payload)?,
            "replay changed the {id} item"
        );
    }
    assert!(rows.next().is_none());

    // A damaged first row must never emit valid-looking truncated JSON.
    Connection::open(&disk)?.execute(
        "UPDATE events SET payload = ? WHERE position = 1",
        ["{}\0trailing"],
    )?;
    let damaged = replay()?;
    assert!(!damaged.status.success() && damaged.stdout.is_empty());
    Ok(())
}

#[test]
fn offline_replay_uses_one_snapshot_across_batches_and_turns()
-> Result<(), Box<dyn std::error::Error>> {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let root = tempfile::tempdir()?;
    for mode in ["delete", "wal"] {
        let disk = root.path().join(format!("snapshot-{mode}.sqlite3"));
        initialize_live_journal(&disk)?;
        let mut writer = Connection::open(&disk)?;
        writer.pragma_update(None, "journal_mode", mode)?;
        writer.busy_timeout(Duration::from_millis(400))?;
        let body = "x".repeat(512 * 1024);
        let initial = writer.transaction()?;
        // Noncontiguous ordinals and positions, including zero, exercise the two ordered seeks.
        for ordinal in [9, 0] {
            let turn = format!("turn-{ordinal}");
            initial.execute(
                "INSERT INTO runs VALUES (?, ?, NULL)",
                rusqlite::params![turn, ordinal],
            )?;
            for pos in (0..12).rev() {
                let id = format!("{ordinal}-{pos}");
                // The text that `json.encode` writes, as in a real journal. The
                // replay encodes it again, and Luau keeps equal strings once.
                let payload =
                    serde_json::json!({"id": id, "output": body, "type": "commandExecution"});
                initial.execute(
                    "INSERT INTO events VALUES (?, ?, ?, 'commandExecution', NULL, ?)",
                    rusqlite::params![turn, id, pos * 2, payload.to_string()],
                )?;
            }
        }
        initial.commit()?;
        let mut command = Command::new(FINO);
        command
            .arg(fixture().with_file_name("sqlite-agent-journal-live.luau"))
            .arg("replay")
            .arg(&disk);
        let mut child = command.stdout(Stdio::piped()).spawn()?;
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let id = |line: &str| -> Result<String, Box<dyn std::error::Error>> {
            let row: serde_json::Value = serde_json::from_str(line)?;
            Ok(row[2].as_str().expect("item ID").to_owned())
        };
        let mut seen = vec![id(&lines.next().expect("first replay row")?)?];
        // The pipe holds less than the remaining output. The first reader still owns its snapshot.
        let update = writer.transaction()?;
        update.execute("INSERT INTO runs VALUES ('new', 4, NULL)", [])?;
        update.execute(
            "INSERT INTO events VALUES ('new', 'new-turn', 1, 'agentMessage', 'ok', '{}'),
        ('turn-0', 'new-item', 25, 'agentMessage', 'ok', '{}')",
            [],
        )?;
        update.commit()?;
        if mode == "wal" {
            let checkpoint = writer.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?;
            assert_eq!(checkpoint, (0, 0, 0));
        }
        for line in lines {
            seen.push(id(&line?)?);
        }
        assert!(child.wait()?.success());
        let mut expected: Vec<_> = [0, 9]
            .into_iter()
            .flat_map(|ordinal| (0..12).map(move |pos| format!("{ordinal}-{pos}")))
            .collect();
        assert_eq!(seen, expected);

        // A fresh VM has less heap than the 12 MiB of distinct stored payloads.
        let lua = Lua::new();
        let entry = fixture().with_file_name("sqlite-agent-journal-live.luau");
        let main: Function = load_module(&lua, &entry)?.raw_get("main")?;
        let ctx = fino::standard_context(&lua, Default::default())?;
        sqlite::install(&lua, &ctx)?;
        let ids = lua.create_table()?;
        let collected = ids.clone();
        lua.globals().set(
            "print",
            lua.create_function(move |_, line: String| {
                let row: serde_json::Value =
                    serde_json::from_str(&line).map_err(fino::mlua::Error::external)?;
                collected.raw_push(row[2].as_str().expect("item ID"))
            })?,
        )?;
        lua.set_memory_limit(10 * 1024 * 1024)?;
        main.call::<()>((ctx, vec!["replay", disk.to_str().unwrap()]))?;
        let ids: Vec<String> = ids.sequence_values().collect::<Result<_, _>>()?;
        expected.splice(12..12, ["new-item".to_owned(), "new-turn".to_owned()]);
        assert_eq!(ids, expected);
        assert_eq!(
            writer.pragma_query_value(None, "journal_mode", |row| row.get::<_, String>(0))?,
            mode
        );
    }
    Ok(())
}

#[test]
fn offline_replay_requires_the_event_schema_even_without_runs()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = root.path().join("empty.db");
    initialize_live_journal(&disk)?;
    let replay = || {
        Command::new(FINO)
            .arg(fixture().with_file_name("sqlite-agent-journal-live.luau"))
            .arg("replay")
            .arg(&disk)
            .output()
    };
    let empty = replay()?;
    assert!(empty.status.success() && empty.stdout.is_empty() && empty.stderr.is_empty());
    Connection::open(&disk)?.execute("DROP TABLE events", [])?;
    let partial = replay()?;
    assert!(!partial.status.success() && partial.stdout.is_empty());
    assert!(String::from_utf8_lossy(&partial.stderr).contains("no such table: events"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn offline_replay_respects_sqlite_temp_directory_when_tmpdir_is_missing()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = root.path().join("empty.db");
    initialize_live_journal(&disk)?;
    let output = Command::new(FINO)
        .arg(fixture().with_file_name("sqlite-agent-journal-live.luau"))
        .args(["replay", disk.to_str().unwrap()])
        .env("TMPDIR", root.path().join("missing"))
        .env("SQLITE_TMPDIR", root.path())
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    Ok(())
}

#[test]
fn snapshot_honors_a_deadline_during_exclusive_source_contention()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = root.path().join("locked.db");
    let writer = Connection::open(&disk)?;
    writer.execute_batch("CREATE TABLE data(i); BEGIN EXCLUSIVE")?;
    let lua = Lua::new();
    let ctx = lua.create_table()?;
    sqlite::install(&lua, &ctx)?;
    let work = lua.load("local ctx, path = ...; ctx.sqlite.with_snapshot(path, function() error('unexpected callback') end)").into_function()?;
    let start = Instant::now();
    let failure = InterruptHandle::default()
        .run_until(start + Duration::from_millis(100), || {
            work.call::<()>((ctx, disk.to_str()))
        })
        .unwrap_err();
    assert!(
        failure.downcast_ref::<fino::DeadlineExceeded>().is_some(),
        "{failure}"
    );
    assert!(start.elapsed() < Duration::from_secs(2));
    Ok(())
}

#[test]
fn last_snapshot_reader_leaves_committed_wal_frames_in_place()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = root.path().join("source.db");
    let wal = root.path().join("source.db-wal");
    let writer = Connection::open(&disk)?;
    writer.set_db_config(
        rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
        true,
    )?;
    writer.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
        CREATE TABLE data(i); INSERT INTO data VALUES (7)",
    )?;
    drop(writer);
    let original = std::fs::read(&disk)?;
    let frames = std::fs::read(&wal)?;
    assert!(!frames.is_empty());
    let lua = Lua::new();
    let ctx = lua.create_table()?;
    sqlite::install(&lua, &ctx)?;
    let work = lua.load("local ctx, path = ...; return ctx.sqlite.with_snapshot(path, function(db) return db:query('SELECT i FROM data').rows[1][1] end)").into_function()?;
    assert_eq!(work.call::<i64>((ctx, disk.to_str()))?, 7);
    assert_eq!(std::fs::read(disk)?, original);
    assert_eq!(std::fs::read(wal)?, frames);
    Ok(())
}

#[test]
fn sqlite_parameter_errors_identify_the_position_and_reason() -> fino::mlua::Result<()> {
    let lua = Lua::new();
    let script = lua
        .load(
            r#"
        local db = ...
        local function reject(method, sql, args, message)
            local ok, err = pcall(method, db, sql, args)
            assert(not ok and string.find(tostring(err), message, 1, true), tostring(err))
        end

        db:execute("CREATE TABLE entries (a, b)")
        reject(db.execute, "INSERT INTO entries VALUES (?, ?)", {1, 0/0},
            "SQLite parameter 2: non-finite number NaN")
        reject(db.query, "SELECT ?", {false}, "SQLite parameter 1: unsupported type boolean")
        reject(db.query, "SELECT ?", {"\xff"}, "SQLite parameter 1: text must be valid UTF-8")
        reject(db.query, "SELECT ?", {{}}, "SQLite parameter 1: kind:")
        reject(db.query, "SELECT ?", {{kind = "other"}}, "SQLite parameter 1: expected kind")
        reject(db.query, "SELECT ?", {{kind = "integer"}}, "SQLite parameter 1: decimal:")
        reject(db.query, "SELECT ?, ?", {1, {kind = "integer", decimal = "9223372036854775808"}},
            "SQLite parameter 2: integer must be a signed 64-bit decimal")
        reject(db.query, "SELECT ?, ?, ?", {1, nil, 3}, "expected 3 positional SQLite parameters")

        -- mlua can represent 2^53 as an i64, while 1e100 stays a double.
        local wide = {kind = "integer", decimal = "9223372036854775807"}
        local row = db:query("SELECT typeof(?1), ?1, typeof(?2), typeof(?3), ?3",
            {1e100, 2^53, wide}).rows[1]
        assert(row[1] == "real" and row[2] == 1e100)
        assert(row[3] == "integer" and row[4] == "integer" and row[5].decimal == wide.decimal)
    "#,
        )
        .into_function()?;
    let db = Connection::open_in_memory().map_err(fino::mlua::Error::external)?;
    sqlite::with_connection(&lua, db, |db| script.call::<()>(db))
}

#[test]
fn sqlite_batches_use_the_same_binding_and_statement_rules_as_execute() -> fino::mlua::Result<()> {
    let lua = Lua::new();
    let script = lua
        .load(
            r#"
        local db = ...
        db:execute("CREATE TABLE entries (value INTEGER)")
        local insert = "INSERT INTO entries VALUES (?)"
        local function reject(sql, rows, message)
            local ok, err = pcall(function()
                db:transaction(function(tx) tx:execute_many(sql, rows) end)
            end)
            assert(not ok and string.find(tostring(err), message, 1, true), tostring(err))
            assert(db:query("SELECT count(*) FROM entries").rows[1][1] == 0)
        end
        reject(insert, {[1] = {1}, [3] = {3}}, "dense array")
        reject(insert, {{1}, false}, "dense array")
        reject(insert, {{1}, {}}, "expected 1 positional SQLite parameters")
        reject(insert, {{1}, {math.huge}}, "SQLite parameter 1: non-finite number")
        reject("SELECT 1", {{}}, "statement without results")
        reject("COMMIT", {{}}, "not authorized")
        local escaped
        assert(db:transaction(function(tx)
            escaped = tx
            assert(tx:execute_many(insert, {}) == 0)
            local inserted = tx:execute_many(insert, {{1}, {2}})
            assert(tx:execute_many("CREATE INDEX IF NOT EXISTS entries_idx ON entries(value)", {{}, {}}) == 0)
            return inserted
        end) == 2)
        assert(not pcall(function() escaped:execute_many(insert, {{3}}) end))
        assert(db:query("SELECT sum(value) FROM entries").rows[1][1] == 3)
        db:transaction(function(tx)
            local ok, err = pcall(function() tx:execute_many(insert, {{4}, {}}) end)
            assert(not ok and string.find(tostring(err), "expected 1 positional SQLite parameters", 1, true))
        end)
        assert(db:query("SELECT sum(value) FROM entries").rows[1][1] == 7)

        db:execute("CREATE TABLE audit (value INTEGER)")
        db:execute("CREATE TRIGGER track AFTER INSERT ON entries BEGIN INSERT INTO audit VALUES (NEW.value); END")
        db:transaction(function(tx)
            assert(tx:execute_many(insert, {{5}, {6}}) == 4)
        end)
        assert(db:query("SELECT sum(value) FROM audit").rows[1][1] == 11)
    "#,
        )
        .into_function()?;
    let db = Connection::open_in_memory().map_err(fino::mlua::Error::external)?;
    sqlite::with_connection(&lua, db, |db| script.call::<()>(db))
}

fn pragma_context(lua: &Lua) -> fino::mlua::Result<fino::mlua::Table> {
    let ctx = lua.create_table()?;
    sqlite::install(lua, &ctx)?;
    Ok(ctx)
}

fn file_pragma<T: rusqlite::types::FromSql>(disk: &Path, name: &str) -> rusqlite::Result<T> {
    Connection::open(disk)?.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
}

#[test]
fn a_script_reads_the_schema_version_and_sets_it_with_its_migration()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = root.path().join("versioned.sqlite3");
    let lua = Lua::new();
    let ctx = pragma_context(&lua)?;
    lua.load(
        r#"
        local ctx, path = ...
        ctx.sqlite.with_open(path, function(db)
            assert(db:user_version() == 0)
            assert(db.set_user_version == nil, "the setter belongs to the transaction")
            local seen = db:transaction(function(tx)
                assert(tx:user_version() == 0)
                tx:execute("CREATE TABLE visits (name TEXT PRIMARY KEY)")
                tx:set_user_version(3)
                -- The connection handle is closed to the script while its transaction runs.
                assert(not pcall(function() return db:user_version() end))
                return tx:user_version()
            end)
            assert(seen == 3 and db:user_version() == 3)

            -- A failed migration takes its version with it.
            local ok, err = pcall(function()
                db:transaction(function(tx)
                    tx:execute("CREATE TABLE later (id INTEGER)")
                    tx:set_user_version(4)
                    assert(tx:user_version() == 4)
                    error("migration failed")
                end)
            end)
            assert(not ok and string.find(tostring(err), "migration failed", 1, true), tostring(err))
            assert(db:user_version() == 3)
            assert(#db:query("SELECT name FROM sqlite_master WHERE name = 'later'").rows == 0)

            -- After a caught OR ROLLBACK there is no transaction left to write in.
            local expired
            local checked = 0
            local committed, lost = pcall(function()
                db:transaction(function(tx)
                    expired = tx
                    tx:execute("INSERT INTO visits VALUES ('ada')")
                    assert(not pcall(function() tx:execute("INSERT OR ROLLBACK INTO visits VALUES ('ada')") end))
                    for _, call in {function() tx:set_user_version(9) end, function() return tx:user_version() end} do
                        local ok, err = pcall(call)
                        assert(not ok and string.find(tostring(err), "already rolled back", 1, true), tostring(err))
                        checked += 1
                    end
                end)
            end)
            assert(not committed and string.find(tostring(lost), "already rolled back", 1, true), tostring(lost))
            assert(checked == 2 and db:user_version() == 3)
            assert(not pcall(function() expired:set_user_version(9) end), "an expired handle still writes")
            assert(db:user_version() == 3)
        end)
        ctx.sqlite.with_read_only(path, function(reader)
            assert(reader:user_version() == 3 and reader:journal_mode() == "delete")
            assert(reader.set_user_version == nil and reader.set_journal_mode == nil)
        end)
    "#,
    )
    .call::<()>((ctx, disk.to_str().unwrap()))?;
    assert_eq!(file_pragma::<i64>(&disk, "user_version")?, 3);
    Ok(())
}

#[test]
fn the_schema_version_accepts_only_whole_numbers_in_the_signed_32_bit_range()
-> Result<(), Box<dyn std::error::Error>> {
    let lua = Lua::new();
    let script = lua
        .load(
            r#"
        local db = ...
        local message = "SQLite user_version must be a whole number from -2147483648 to 2147483647"
        db:transaction(function(tx)
            for _, version in {-2147483648, 2147483647, 0, 7.0} do
                tx:set_user_version(version)
                assert(tx:user_version() == version, version)
            end
            local rejected = {1.5, 0/0, math.huge, -math.huge, 2147483648, -2147483649, 1e300, "7", true, {}}
            for _, version in rejected do
                local ok, err = pcall(function() tx:set_user_version(version) end)
                assert(not ok and string.find(tostring(err), message, 1, true), tostring(err))
            end
            local ok = pcall(function() tx:set_user_version() end)
            assert(not ok and tx:user_version() == 7)
        end)
        assert(db:user_version() == 7)
    "#,
        )
        .into_function()?;
    let db = Connection::open_in_memory()?;
    sqlite::with_connection(&lua, db, |db| script.call::<()>(db))?;
    Ok(())
}

#[test]
fn a_script_creates_a_wal_file_and_only_delete_and_wal_can_be_set()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = root.path().join("wal.sqlite3");
    let lua = Lua::new();
    let ctx = pragma_context(&lua)?;
    let script = lua
        .load(
            r#"
        local ctx, path = ...
        ctx.sqlite.with_open(path, function(db)
            assert(db:journal_mode() == "delete")
            db:set_journal_mode("wal")
            db:set_journal_mode("wal")
            assert(db:journal_mode() == "wal")
            db:execute("CREATE TABLE visits (name TEXT PRIMARY KEY)")
            local invalid = 'SQLite journal mode must be "delete" or "wal"'
            for _, mode in {"off", "memory", "truncate", "persist", "WAL", "wal; PRAGMA writable_schema = 1", 1, true} do
                local ok, err = pcall(function() db:set_journal_mode(mode) end)
                assert(not ok and string.find(tostring(err), invalid, 1, true), tostring(err))
            end
            assert(not pcall(function() db:set_journal_mode() end))
            db:transaction(function(tx)
                assert(tx.set_journal_mode == nil and tx.journal_mode == nil)
                -- The connection handle is closed to the script while its transaction runs.
                assert(not pcall(function() db:set_journal_mode("delete") end))
                assert(not pcall(function() return db:journal_mode() end))
            end)
            assert(db:journal_mode() == "wal")
        end)
    "#,
        )
        .into_function()?;
    script.call::<()>((&ctx, disk.to_str().unwrap()))?;
    assert_eq!(file_pragma::<String>(&disk, "journal_mode")?, "wal");

    lua.load(
        r#"
        local ctx, path = ...
        ctx.sqlite.with_open(path, function(db)
            assert(db:journal_mode() == "wal")
            db:set_journal_mode("delete")
            assert(db:journal_mode() == "delete")
        end)
        -- A memory database keeps its own mode, and the script is told so.
        ctx.sqlite.with_open(":memory:", function(db)
            assert(db:journal_mode() == "memory")
            local ok, err = pcall(function() db:set_journal_mode("wal") end)
            assert(not ok and string.find(tostring(err), 'SQLite journal mode is "memory", not "wal"', 1, true), tostring(err))
        end)
    "#,
    )
    .call::<()>((&ctx, disk.to_str().unwrap()))?;
    assert_eq!(file_pragma::<String>(&disk, "journal_mode")?, "delete");
    Ok(())
}

#[test]
fn a_journal_mode_change_stays_on_main_and_fails_while_another_connection_holds_the_file()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = root.path().join("main.sqlite3");
    let extra = root.path().join("extra.sqlite3");
    Connection::open(&extra)?.execute("CREATE TABLE other (id INTEGER)", [])?;
    let lua = Lua::new();
    let switch = lua
        .load("local db = ...; db:set_journal_mode('wal'); return db:journal_mode()")
        .into_function()?;

    // A host connection can carry an attached database. Only main changes.
    let host = Connection::open(&disk)?;
    host.execute("CREATE TABLE visits (name TEXT)", [])?;
    host.execute("ATTACH DATABASE ?1 AS extra", [extra.to_str()])?;
    let mode = sqlite::with_connection(&lua, host, |db| switch.call::<String>(db))?;
    assert_eq!(mode, "wal");
    assert_eq!(file_pragma::<String>(&disk, "journal_mode")?, "wal");
    assert_eq!(file_pragma::<String>(&extra, "journal_mode")?, "delete");

    // Leaving WAL needs the file to itself. A reader elsewhere makes it fail.
    let back = lua
        .load("local db = ...; db:set_journal_mode('delete')")
        .into_function()?;
    let reader = Connection::open(&disk)?;
    reader.execute_batch("BEGIN; SELECT count(*) FROM visits")?;
    let host = Connection::open(&disk)?;
    host.busy_timeout(Duration::ZERO)?;
    let started = Instant::now();
    let error = sqlite::with_connection(&lua, host, |db| back.call::<()>(db)).unwrap_err();
    assert!(error.to_string().contains("locked"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(1));
    drop(reader);
    assert_eq!(file_pragma::<String>(&disk, "journal_mode")?, "wal");
    Ok(())
}

#[test]
fn a_snapshot_changes_only_its_private_copy_and_keeps_the_source_version()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = root.path().join("source.sqlite3");
    Connection::open(&disk)?
        .execute_batch("CREATE TABLE visits (name TEXT); PRAGMA user_version = 5")?;
    let lua = Lua::new();
    let ctx = pragma_context(&lua)?;
    lua.load(
        r#"
        local ctx, path = ...
        ctx.sqlite.with_snapshot(path, function(db)
            assert(db:user_version() == 5)
            db:set_journal_mode("wal")
            assert(db:journal_mode() == "wal")
            db:transaction(function(tx) tx:set_user_version(6) end)
            assert(db:user_version() == 6)
        end)
    "#,
    )
    .call::<()>((ctx, disk.to_str().unwrap()))?;
    assert_eq!(file_pragma::<String>(&disk, "journal_mode")?, "delete");
    assert_eq!(file_pragma::<i64>(&disk, "user_version")?, 5);
    Ok(())
}

#[cfg(unix)]
#[test]
fn an_owned_file_keeps_its_journal_mode_and_still_carries_a_schema_version()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = root.path().canonicalize()?.join("owned.sqlite3");
    let lua = Lua::new();
    let ctx = pragma_context(&lua)?;
    lua.load(
        r#"
        local ctx, path = ...
        ctx.sqlite.with_owned_file(path, nil, function(owner)
            local before = owner:journal_mode()
            for _, mode in {"wal", "delete"} do
                local ok, err = pcall(function() owner:set_journal_mode(mode) end)
                assert(not ok and string.find(tostring(err), "journal mode is fixed on an owned file", 1, true), tostring(err))
            end
            assert(owner:journal_mode() == before)
            owner:transaction(function(tx)
                tx:execute("CREATE TABLE review (id INTEGER)")
                tx:set_user_version(2)
            end)
            assert(owner:user_version() == 2)
        end)
        ctx.sqlite.with_owned_file(path, function(reader)
            assert(reader:user_version() == 2 and type(reader:journal_mode()) == "string")
        end, function(owner)
            assert(owner:user_version() == 2)
        end)
    "#,
    )
    .call::<()>((ctx, disk.to_str().unwrap()))?;
    assert_eq!(file_pragma::<i64>(&disk, "user_version")?, 2);
    Ok(())
}

#[test]
fn script_sql_still_cannot_run_a_pragma_in_any_spelling() -> Result<(), Box<dyn std::error::Error>>
{
    let root = tempfile::tempdir()?;
    let disk = root.path().join("denied.sqlite3");
    Connection::open(&disk)?.execute("CREATE TABLE visits (name TEXT)", [])?;
    let lua = Lua::new();
    let ctx = pragma_context(&lua)?;
    lua.load(
        r#"
        local ctx, path = ...
        local denied = {
            "PRAGMA user_version", "PRAGMA user_version = 1", "PRAGMA main.user_version = 1",
            "PRAGMA journal_mode", "PRAGMA journal_mode = WAL", "PRAGMA main.journal_mode = OFF",
            "PRAGMA synchronous = OFF", "PRAGMA writable_schema = 1",
            "SELECT * FROM pragma_user_version", "SELECT * FROM pragma_user_version()",
            "SELECT * FROM pragma_journal_mode", "SELECT * FROM pragma_journal_mode()",
            "SELECT user_version FROM main.pragma_user_version",
        }
        local function refused(run, sql)
            local ok, err = pcall(run, sql)
            assert(not ok and string.find(tostring(err), "not authorized", 1, true), `{sql}: {err}`)
        end
        -- SQLite authorizes a table-valued pragma when the statement runs, and
        -- execute turns a SELECT away before that.
        local function unrun(run, sql)
            if string.sub(sql, 1, 6) ~= "SELECT" then
                return refused(run, sql)
            end
            local ok, err = pcall(run, sql)
            assert(not ok and string.find(tostring(err), "statement without results", 1, true), `{sql}: {err}`)
        end
        ctx.sqlite.with_open(path, function(db)
            for _, sql in denied do
                unrun(function(sql) db:execute(sql) end, sql)
                refused(function(sql) db:query(sql) end, sql)
                db:transaction(function(tx)
                    unrun(function(sql) tx:execute(sql) end, sql)
                    refused(function(sql) tx:query(sql) end, sql)
                    unrun(function(sql) tx:execute_many(sql, {{}}) end, sql)
                    -- The host methods work next to the refused script SQL.
                    tx:set_user_version(tx:user_version() + 1)
                end)
            end
            assert(db:user_version() == #denied and db:journal_mode() == "delete")
        end)
        ctx.sqlite.with_read_only(path, function(reader)
            for _, sql in denied do
                refused(function(sql) reader:query(sql) end, sql)
            end
            assert(reader:user_version() == #denied)
        end)
    "#,
    )
    .call::<()>((ctx, disk.to_str().unwrap()))?;
    Ok(())
}

#[test]
fn strict_mode_types_the_new_methods_and_leaves_statements_adapters_alone()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let check = |name: &str, body: &str| -> std::io::Result<std::process::Output> {
        let file = root.path().join(name);
        std::fs::write(
            &file,
            format!(
                "--!strict\nlocal sqlite = require(\"@fino/sqlite\")\nlocal function run(ctx: sqlite.Context, path: string)\n{body}\nend\nreturn run\n"
            ),
        )?;
        Command::new(FINO).arg("check").arg(file).output()
    };
    let accepted = check(
        "accepted.luau",
        r#"
    -- An adapter written against Statements, with a hand-built implementation.
    local function count(statements: sqlite.Statements): number
        return #statements:query("SELECT 1").rows + statements:execute("DELETE FROM visits")
    end
    local fake: sqlite.Statements = {
        execute = function(_, _sql: string, _args: sqlite.Parameters?): number return 0 end,
        query = function(_, _sql: string, _args: sqlite.Parameters?): sqlite.Result return {columns = {}, rows = {}} end,
    }
    local total = count(fake)
    local version: number, mode: string = sqlite.with_open(ctx, path, function(db)
        local wal: sqlite.JournalMode = "wal"
        db:set_journal_mode(wal)
        db:set_journal_mode("delete")
        total += count(db)
        local now: number = db:transaction(function(tx: sqlite.Transaction): number
            total += count(tx)
            tx:set_user_version(tx:user_version() + 1)
            return tx:user_version()
        end)
        return now + db:user_version(), db:journal_mode()
    end)
    local read: number, kept: string = sqlite.with_read_only(ctx, path, function(reader: sqlite.Reader)
        return reader:user_version(), reader:journal_mode()
    end)
    return version + read + total, mode .. kept
"#,
    )?;
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    for (name, body) in [
        (
            "mode.luau",
            r#"sqlite.with_open(ctx, path, function(db) db:set_journal_mode("off") end)"#,
        ),
        (
            "connection-setter.luau",
            r#"sqlite.with_open(ctx, path, function(db) db:set_user_version(1) end)"#,
        ),
        (
            "reader-setter.luau",
            r#"sqlite.with_read_only(ctx, path, function(reader) reader:set_journal_mode("wal") end)"#,
        ),
        (
            "version-type.luau",
            r#"sqlite.with_open(ctx, path, function(db) db:transaction(function(tx) tx:set_user_version("1") end) end)"#,
        ),
        (
            "statements.luau",
            r#"local function f(s: sqlite.Statements) return s:user_version() end; return f"#,
        ),
    ] {
        let rejected = check(name, body)?;
        assert!(!rejected.status.success(), "{name} passed the strict check");
    }
    Ok(())
}

#[test]
fn an_immediate_migration_waits_for_a_concurrent_one() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = pragma_context(&lua)?;
    // The migration in docs/sqlite.md, with the transaction mode as a switch.
    let migrate = lua
        .load(
            r#"
        local ctx, path, mode = ...
        return ctx.sqlite.with_open(path, function(db)
            return db:transaction(function(tx)
                local version = tx:user_version()
                if version < 1 then
                    tx:execute("CREATE TABLE visits (name TEXT PRIMARY KEY, count INTEGER NOT NULL)")
                    tx:set_user_version(1)
                end
                return version
            end, {mode = mode})
        end)
    "#,
        )
        .into_function()?;
    for journal in ["DELETE", "WAL"] {
        for mode in ["deferred", "immediate"] {
            let disk = root.path().join(format!("{journal}-{mode}.sqlite3"));
            let holder = Connection::open(&disk)?;
            holder.pragma_update(None, "journal_mode", journal)?;
            // Another first run has migrated and not yet committed.
            holder.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE visits (name TEXT PRIMARY KEY, count INTEGER NOT NULL);
                 PRAGMA user_version = 1",
            )?;
            let released = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                holder.execute_batch("COMMIT").unwrap();
            });
            let started = Instant::now();
            let result = migrate.call::<i64>((&ctx, disk.to_str().unwrap(), mode));
            let waited = started.elapsed();
            released.join().unwrap();
            if mode == "immediate" {
                // It waited for the lock, then saw the committed version and did nothing.
                assert_eq!(result?, 1, "{journal}");
                assert!(
                    waited >= Duration::from_millis(150),
                    "{journal}: {waited:?}"
                );
            } else {
                // A deferred transaction reads version 0 and fails at once on its first write.
                let error = result.unwrap_err();
                assert!(error.to_string().contains("locked"), "{journal}: {error}");
                assert!(waited < Duration::from_millis(250), "{journal}: {waited:?}");
            }
            assert_eq!(file_pragma::<i64>(&disk, "user_version")?, 1, "{journal}");
        }
    }
    Ok(())
}

const VISITS: &str = "CREATE TABLE visits (name TEXT PRIMARY KEY, count INTEGER NOT NULL)";

fn visits_database(root: &Path, journal: &str) -> rusqlite::Result<std::path::PathBuf> {
    let disk = root.join(format!("{journal}.sqlite3"));
    let setup = Connection::open(&disk)?;
    setup.pragma_update(None, "journal_mode", journal)?;
    setup.execute(VISITS, [])?;
    Ok(disk)
}

/// A second connection that holds the write lock, as process A does in #214.
fn hold_write_lock(disk: &Path, begin: &str) -> rusqlite::Result<Connection> {
    let holder = Connection::open(disk)?;
    holder.execute_batch(&format!(
        "{begin}; INSERT OR REPLACE INTO visits VALUES ('held', 1)"
    ))?;
    Ok(holder)
}

/// Commits after `wait` and returns the times just before and just after the commit.
fn release_after(
    holder: Connection,
    wait: Duration,
) -> std::thread::JoinHandle<(Instant, Instant)> {
    std::thread::spawn(move || {
        std::thread::sleep(wait);
        let before = Instant::now();
        holder.execute_batch("COMMIT").unwrap();
        (before, Instant::now())
    })
}

fn lock_context(lua: &Lua) -> fino::mlua::Result<fino::mlua::Table> {
    let ctx = lua.create_table()?;
    sqlite::install(lua, &ctx)?;
    Ok(ctx)
}

const READ_THEN_WRITE: &str = r#"
    local ctx, path, open, mode, began = ...
    return ctx.sqlite.with_open(path, function(db)
        return db:transaction(function(tx)
            if began then began() end
            local seen = tx:query("SELECT count(*) FROM visits").rows[1][1]
            tx:execute("INSERT INTO visits VALUES ('script', ?1)", {seen})
            return seen
        end, mode)
    end, open)
"#;

#[test]
fn an_immediate_transaction_waits_for_a_held_lock_where_a_deferred_read_then_write_fails_at_once()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let lua = Lua::new();
    let ctx = lock_context(&lua)?;
    let work = lua.load(READ_THEN_WRITE).into_function()?;
    let classify = lua
        .load(
            r#"
        local ctx, work, path, open, mode = ...
        local ok, err = pcall(work, ctx, path, open, mode)
        assert(not ok, "the write did not meet the lock")
        local failure = assert(ctx.sqlite.failure(err), tostring(err))
        assert(table.isfrozen(failure) and string.find(failure.message, "locked", 1, true), failure.message)
        return failure.kind
    "#,
        )
        .into_function()?;
    for journal in ["DELETE", "WAL"] {
        let disk = visits_database(root.path(), journal)?;
        let path = disk.to_str().unwrap();
        let immediate = lua.create_table_from([("mode", "immediate")])?;

        let holder = hold_write_lock(&disk, "BEGIN IMMEDIATE")?;
        let started = Instant::now();
        let kind: String = classify.call((&ctx, &work, path, Value::Nil, Value::Nil))?;
        assert_eq!(kind, "busy", "{journal}");
        let deferred = lua.create_table_from([("mode", "deferred")])?;
        let kind: String = classify.call((&ctx, &work, path, Value::Nil, deferred))?;
        assert_eq!(kind, "busy", "{journal}");
        assert!(started.elapsed() < Duration::from_secs(2), "{journal}");

        let began = Arc::new(OnceLock::new());
        let slot = Arc::clone(&began);
        let mark = lua.create_function(move |_, ()| {
            slot.set(Instant::now()).unwrap();
            Ok(())
        })?;

        let released = release_after(holder, Duration::from_millis(300));
        let started = Instant::now();
        let seen: i64 = work.call((&ctx, path, Value::Nil, immediate, mark))?;
        let waited = started.elapsed();
        let (releasing, done) = released.join().unwrap();
        let after_start = |at: Instant| at.duration_since(started);
        println!(
            "{journal}: release began {:?}, release finished {:?}, transaction began {:?}, \
             call returned {waited:?}",
            after_start(releasing),
            after_start(done),
            after_start(*began.get().expect("the transaction did not begin")),
        );
        // The script read the holder's committed row before it wrote its own.
        assert_eq!(seen, 1, "{journal}");
        assert!(
            waited >= Duration::from_millis(150),
            "{journal}: {waited:?}"
        );
        assert!(waited < Duration::from_secs(4), "{journal}: {waited:?}");
        let rows: i64 =
            Connection::open(&disk)?.query_row("SELECT count(*) FROM visits", [], |r| r.get(0))?;
        assert_eq!(rows, 2, "{journal}");
    }
    Ok(())
}

#[test]
fn a_zero_busy_timeout_fails_at_once_and_a_short_one_stops_at_its_budget()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = visits_database(root.path(), "DELETE")?;
    let lua = Lua::new();
    let ctx = lock_context(&lua)?;
    let _holder = hold_write_lock(&disk, "BEGIN IMMEDIATE")?;
    let attempt = lua
        .load(
            r#"
        local ctx, path, budget, mode = ...
        local ok, err = pcall(ctx.sqlite.with_open, path, function(db)
            if mode then
                db:transaction(function(tx) error("the transaction began") end, {mode = mode})
            else
                db:execute("INSERT INTO visits VALUES ('script', 1)")
            end
        end, {busy_timeout = budget})
        assert(not ok, "the write did not meet the lock")
        return assert(ctx.sqlite.failure(err), tostring(err)).kind
    "#,
        )
        .into_function()?;
    let path = disk.to_str().unwrap();
    for mode in [None, Some("immediate")] {
        let started = Instant::now();
        assert_eq!(attempt.call::<String>((&ctx, path, 0, mode))?, "busy");
        assert!(started.elapsed() < Duration::from_secs(1), "{mode:?}");

        let started = Instant::now();
        assert_eq!(attempt.call::<String>((&ctx, path, 0.2, mode))?, "busy");
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(200), "{mode:?}: {waited:?}");
        assert!(waited < Duration::from_secs(3), "{mode:?}: {waited:?}");
    }
    Ok(())
}

#[test]
fn the_deadline_and_an_interrupt_bound_a_lock_wait_on_every_fino_opened_connection()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = visits_database(root.path(), "DELETE")?;
    let lua = Lua::new();
    let ctx = lock_context(&lua)?;
    // An exclusive holder also blocks readers in rollback-journal mode.
    let _holder = hold_write_lock(&disk, "BEGIN EXCLUSIVE")?;
    let path = disk.to_str().unwrap();
    let scripts = [
        "local ctx, path = ...; ctx.sqlite.with_open(path, function(db) db:execute(\"INSERT INTO visits VALUES ('script', 1)\") end)",
        "local ctx, path = ...; ctx.sqlite.with_open(path, function(db) db:query(\"INSERT INTO visits VALUES ('script', 1) RETURNING rowid\") end)",
        "local ctx, path = ...; ctx.sqlite.with_open(path, function(db) db:transaction(function() end, {mode = 'immediate'}) end)",
        "local ctx, path = ...; ctx.sqlite.with_read_only(path, function(db) db:query('SELECT count(*) FROM visits') end)",
    ];
    for script in scripts {
        let work = lua.load(script).into_function()?;
        let interrupt = InterruptHandle::default();
        let started = Instant::now();
        let error = interrupt
            .run_until(Instant::now() + Duration::from_millis(150), || {
                work.call::<()>((&ctx, path))
            })
            .unwrap_err();
        assert!(
            error.downcast_ref::<fino::DeadlineExceeded>().is_some(),
            "{script}: {error}"
        );
        assert!(started.elapsed() < Duration::from_secs(2), "{script}");

        let requester = interrupt.clone();
        let request = std::thread::spawn(move || {
            while !requester.request() {
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let started = Instant::now();
        let error = interrupt
            .run(|| {
                std::thread::sleep(Duration::from_millis(20));
                work.call::<()>((&ctx, path))
            })
            .unwrap_err();
        request.join().unwrap();
        assert!(
            error.downcast_ref::<fino::Interrupted>().is_some(),
            "{script}: {error}"
        );
        assert!(started.elapsed() < Duration::from_secs(2), "{script}");
    }
    Ok(())
}

#[test]
fn sqlite_failure_reports_busy_and_locked_and_nothing_else()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = visits_database(root.path(), "DELETE")?;
    let lua = Lua::new();
    let ctx = lock_context(&lua)?;
    let shared = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
        | rusqlite::OpenFlags::SQLITE_OPEN_SHARED_CACHE
        | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    // Two shared-cache connections conflict on a table lock, not a file lock.
    let writer = Connection::open_with_flags(&disk, shared)?;
    writer.execute_batch("BEGIN; INSERT INTO visits VALUES ('held', 1)")?;
    let reader = Connection::open_with_flags(&disk, shared)?;
    let script = lua
        .load(
            r#"
        local ctx, db = ...
        local classify = ctx.sqlite.failure
        local ok, err = pcall(function()
            return db:transaction(function(tx) return tx:query("SELECT count(*) FROM visits") end)
        end)
        assert(not ok, "the shared-cache read did not meet the table lock")
        local failure = assert(classify(err), tostring(err))
        assert(failure.kind == "locked", failure.kind)

        db:execute("CREATE TEMP TABLE own (id INTEGER PRIMARY KEY)")
        db:execute("INSERT INTO own VALUES (1)")
        local _, constraint = pcall(function() db:execute("INSERT INTO own VALUES (1)") end)
        assert(string.find(tostring(constraint), "UNIQUE", 1, true), tostring(constraint))
        assert(classify(constraint) == nil)
        local _, plain = pcall(error, "database is locked")
        assert(classify(plain) == nil and classify(nil) == nil and classify({kind = "busy"}) == nil)
    "#,
        )
        .into_function()?;
    sqlite::with_connection(&lua, reader, |db| script.call::<()>((&ctx, db)))?;
    drop(writer);

    Ok(())
}

#[test]
fn open_and_transaction_options_reject_unknown_keys_and_invalid_values()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = visits_database(root.path(), "DELETE")?;
    let lua = Lua::new();
    let ctx = lock_context(&lua)?;
    lua.load(
        r#"
        local ctx, path = ...
        local ran = 0
        local function reject(open, options, message)
            local ok, err = pcall(open, path, function() ran += 1 end, options)
            assert(not ok and string.find(tostring(err), message, 1, true), tostring(err))
        end
        for name, open in {with_open = ctx.sqlite.with_open, with_read_only = ctx.sqlite.with_read_only} do
            local invalid = `sqlite.{name}: busy_timeout must be a finite number of seconds, zero or greater`
            reject(open, {busy_timeout = -1}, invalid)
            reject(open, {busy_timeout = 0/0}, invalid)
            reject(open, {busy_timeout = math.huge}, invalid)
            reject(open, {busy_timeout = "5"}, invalid)
            reject(open, {busy_timeout = true}, invalid)
            local level = `sqlite.{name}: synchronous must be "normal" or "full"`
            for _, value in {"off", "OFF", "extra", "FULL", 0, 1, true} :: {any} do
                reject(open, {synchronous = value}, level)
            end
            reject(open, {busy_timeout_ms = 5000}, `sqlite.{name}: busy_timeout_ms was replaced by busy_timeout, in seconds`)
            reject(open, {busy_timout = 5}, `sqlite.{name}: unknown option busy_timout`)
            reject(open, {5000}, `sqlite.{name}: unknown option of type`)
            assert(not pcall(open, path, function() ran += 1 end, 5000))
            open(path, function() ran += 1 end, {})
            open(path, function() ran += 1 end, {busy_timeout = 0})
            open(path, function() ran += 1 end, {busy_timeout = 1e300})
        end
        assert(ran == 6, ran)

        ctx.sqlite.with_open(path, function(db)
            local function reject(options, message)
                local ok, err = pcall(function() db:transaction(function() ran += 1 end, options) end)
                assert(not ok and string.find(tostring(err), message, 1, true), tostring(err))
            end
            local invalid = 'db:transaction: mode must be "deferred" or "immediate"'
            reject({mode = "exclusive"}, invalid)
            reject({mode = "IMMEDIATE"}, invalid)
            reject({mode = 1}, invalid)
            reject({immediate = true}, "db:transaction: unknown option immediate")
            assert(not pcall(function() db:transaction(function() ran += 1 end, "immediate") end))
            for _, options in {{}, {mode = "deferred"}, {mode = "immediate"}} do
                db:transaction(function() ran += 1 end, options)
            end
            -- A rejected option leaves no transaction open.
            db:execute("INSERT INTO visits VALUES ('after', 1)")
        end)
        assert(ran == 9, ran)
    "#,
    )
    .call::<()>((ctx, disk.to_str().unwrap()))?;
    Ok(())
}

#[test]
fn script_sql_still_cannot_set_the_busy_timeout_or_begin_a_transaction()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = visits_database(root.path(), "DELETE")?;
    let lua = Lua::new();
    let ctx = lock_context(&lua)?;
    lua.load(
        r#"
        local ctx, path = ...
        local function refused(run, sql)
            local ok, err = pcall(run, sql)
            assert(not ok and string.find(tostring(err), "not authorized", 1, true), `{sql}: {err}`)
        end
        local denied = {
            "PRAGMA busy_timeout = 5000", "PRAGMA busy_timeout", "BEGIN IMMEDIATE", "BEGIN",
            "BEGIN EXCLUSIVE", "COMMIT", "ROLLBACK", "SAVEPOINT s",
        }
        ctx.sqlite.with_open(path, function(db)
            for _, sql in denied do
                refused(function(sql) db:execute(sql) end, sql)
                refused(function(sql) db:query(sql) end, sql)
                for _, mode in {"deferred", "immediate"} do
                    db:transaction(function(tx)
                        refused(function(sql) tx:execute(sql) end, sql)
                        refused(function(sql) tx:query(sql) end, sql)
                    end, {mode = mode})
                end
            end
        end)
        ctx.sqlite.with_read_only(path, function(db)
            for _, sql in denied do
                refused(function(sql) db:query(sql) end, sql)
            end
        end)
    "#,
    )
    .call::<()>((ctx, disk.to_str().unwrap()))?;
    Ok(())
}

#[test]
fn the_shared_database_example_waits_for_another_process_and_reports_a_busy_lock()
-> Result<(), Box<dyn std::error::Error>> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/sqlite-busy.luau");
    let checked = Command::new(FINO).arg("check").arg(&script).output()?;
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let root = tempfile::tempdir()?;
    let disk = visits_database(root.path(), "DELETE")?;
    Connection::open(&disk)?.execute("INSERT INTO visits VALUES ('ada', 41)", [])?;

    // This process holds the lock for a while, as process A does in #214.
    let released = release_after(
        hold_write_lock(&disk, "BEGIN IMMEDIATE")?,
        Duration::from_millis(400),
    );
    let started = Instant::now();
    let output = Command::new(FINO)
        .arg(&script)
        .arg(&disk)
        .arg("ada")
        .output()?;
    let waited = started.elapsed();
    released.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "ada: 42\n");
    assert!(waited >= Duration::from_millis(200), "{waited:?}");

    let _holder = hold_write_lock(&disk, "BEGIN IMMEDIATE")?;
    let started = Instant::now();
    let output = Command::new(FINO)
        .arg(&script)
        .arg(&disk)
        .arg("ada")
        .arg("0")
        .output()?;
    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "busy, retrying\nbusy, retrying\n"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("database is locked"), "{stderr}");
    assert!(started.elapsed() < Duration::from_secs(4));
    Ok(())
}

#[test]
fn a_host_connection_keeps_its_busy_handler_and_transaction_default_unless_it_opts_in()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = visits_database(root.path(), "DELETE")?;
    let lua = Lua::new();
    let ctx = lock_context(&lua)?;
    let write = lua
        .load("local db = ...; db:execute(\"INSERT INTO visits VALUES ('host', 1)\")")
        .into_function()?;
    let read_then_write = lua
        .load(
            r#"
        local db = ...
        return db:transaction(function(tx)
            local seen = tx:query("SELECT count(*) FROM visits").rows[1][1]
            tx:execute("INSERT INTO visits VALUES ('default', ?1)", {seen})
            return seen
        end)
    "#,
        )
        .into_function()?;
    let classify: Function = ctx
        .raw_get::<fino::mlua::Table>("sqlite")?
        .raw_get("failure")?;
    let host = |behavior| -> rusqlite::Result<Connection> {
        let mut connection = Connection::open(&disk)?;
        connection.busy_timeout(Duration::ZERO)?;
        connection.set_transaction_behavior(behavior);
        Ok(connection)
    };
    let deferred = rusqlite::TransactionBehavior::Deferred;

    // with_connection leaves the host's zero timeout in place.
    let holder = hold_write_lock(&disk, "BEGIN IMMEDIATE")?;
    let started = Instant::now();
    let error =
        sqlite::with_connection(&lua, host(deferred)?, |db| write.call::<()>(db)).unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(1));
    let failure: fino::mlua::Table = classify.call(Value::Error(Box::new(error)))?;
    assert_eq!(failure.get::<String>("kind")?, "busy");

    // The opt-in replaces it with the bounded wait.
    let released = release_after(holder, Duration::from_millis(300));
    let options = sqlite::ConnectionOptions::default().busy_timeout(Duration::from_secs(4));
    sqlite::with_connection_with_options(&lua, host(deferred)?, options, |db| {
        write.call::<()>(db)
    })?;
    released.join().unwrap();

    // With no mode, the transaction uses the behavior the host configured.
    let released = release_after(
        hold_write_lock(&disk, "BEGIN IMMEDIATE")?,
        Duration::from_millis(300),
    );
    let immediate = host(rusqlite::TransactionBehavior::Immediate)?;
    let seen = sqlite::with_connection_with_options(&lua, immediate, options, |db| {
        read_then_write.call::<i64>(db)
    })?;
    released.join().unwrap();
    // The held row and the host row, read after the holder committed.
    assert_eq!(seen, 2);
    Ok(())
}

#[test]
fn strict_mode_keeps_multiple_returns_with_and_without_options_and_rejects_wrong_options()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let check = |name: &str, body: &str| -> std::io::Result<std::process::Output> {
        let file = root.path().join(name);
        std::fs::write(
            &file,
            format!(
                "--!strict\nlocal sqlite = require(\"@fino/sqlite\")\nlocal function run(ctx: sqlite.Context, path: string)\n{body}\nend\nreturn run\n"
            ),
        )?;
        Command::new(FINO).arg("check").arg(file).output()
    };
    let accepted = check(
        "accepted.luau",
        r#"
    local function pair(tx: sqlite.Transaction): (number, string)
        return tx:execute("DELETE FROM visits"), "done"
    end
    -- Calls written before the options existed.
    local a: number, b: string = sqlite.with_open(ctx, path, function(db)
        return db:transaction(pair)
    end)
    local c: number, d: string = sqlite.with_read_only(ctx, path, function(db)
        return #db:query("SELECT 1").rows, "read"
    end)
    -- The same calls with options.
    local e: number, f: string = sqlite.with_open(ctx, path, function(db)
        local n: number, s: string = db:transaction(pair, {mode = "immediate"})
        local m: number, t: string = db:transaction(pair, {mode = "deferred"})
        return n + m, s .. t
    end, {busy_timeout = 0.25, synchronous = "normal"})
    local g: number, h: string = sqlite.with_read_only(ctx, path, function(db)
        return #db:query("SELECT 1").rows, "read"
    end, {busy_timeout = 0})
    -- One option without the other, in both openers.
    sqlite.with_open(ctx, path, function(db) end, {busy_timeout = 0.25})
    sqlite.with_open(ctx, path, function(db) end, {synchronous = "normal"})
    sqlite.with_read_only(ctx, path, function(db) end, {synchronous = "full"})
    -- Optional values, alone and together.
    local wait: number? = tonumber("0.25")
    local level: ("normal" | "full")? = if wait then "normal" else nil
    sqlite.with_open(ctx, path, function(db) end, {busy_timeout = wait})
    sqlite.with_open(ctx, path, function(db) end, {synchronous = level})
    sqlite.with_open(ctx, path, function(db) end, {busy_timeout = wait, synchronous = level})
    sqlite.with_read_only(ctx, path, function(db) end, {busy_timeout = wait})
    sqlite.with_read_only(ctx, path, function(db) end, {synchronous = level})
    -- An empty options literal in a generic call needs the annotation.
    local defaults: sqlite.OpenOptions = {}
    local ok, err = pcall(sqlite.with_open, ctx, path, function(db) return 1, "x" end, defaults)
    local failure: sqlite.Failure? = if ok then nil else sqlite.failure(ctx, err)
    local retry: boolean = failure ~= nil and failure.kind == "busy"
    return a + c + e + g, b .. d .. f .. h, retry
"#,
    )?;
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    for (name, body) in [
        (
            "mode.luau",
            r#"sqlite.with_open(ctx, path, function(db) db:transaction(function() end, {mode = "exclusive"}) end)"#,
        ),
        (
            "timeout.luau",
            r#"sqlite.with_open(ctx, path, function(db) end, {busy_timeout = "0.25"})"#,
        ),
        (
            "synchronous.luau",
            r#"sqlite.with_open(ctx, path, function(db) end, {synchronous = "off"})"#,
        ),
        (
            "kind.luau",
            r#"local failure = assert(sqlite.failure(ctx, nil)); local kind: "retry" = failure.kind; return kind"#,
        ),
    ] {
        let rejected = check(name, body)?;
        assert!(!rejected.status.success(), "{name} passed the strict check");
    }
    Ok(())
}

#[test]
fn the_wrappers_pass_two_arguments_to_a_host_provider_when_options_are_absent()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let file = root.path().join("provider.luau");
    std::fs::write(
        &file,
        r##"
local sqlite = require("@fino/sqlite")
-- An embedded provider written before the options existed.
local function strict(...)
    assert(select("#", ...) == 2, `provider received {select("#", ...)} arguments`)
    local path, use = ...
    return use(path), "two"
end
local function current(...)
    local path, use, options = ...
    assert(select("#", ...) == 3 and options.busy_timeout == 0.25, "options were not forwarded")
    return use(path), "three"
end
local function run()
    local old = {sqlite = {with_open = strict, with_read_only = strict}}
    local new = {sqlite = {with_open = current, with_read_only = current}}
    local function echo(db) return db end
    for _, name in {"with_open", "with_read_only"} do
        local open = (sqlite :: any)[name]
        local value, count = open(old, name, echo)
        assert(value == name and count == "two")
        value, count = open(old, name, echo, nil)
        assert(value == name and count == "two")
        value, count = open(new, name, echo, {busy_timeout = 0.25})
        assert(value == name and count == "three")
    end
end
return {run = run}
"##,
    )?;
    let lua = Lua::new();
    let module = load_module(&lua, &file)?;
    module.raw_get::<Function>("run")?.call::<()>(())?;
    Ok(())
}

#[test]
fn result_helpers_read_rows_by_name_and_refuse_a_cell_of_another_type()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let script = root.path().join("records.luau");
    std::fs::write(
        &script,
        r#"--!strict
-- fino: script
local host = require("@fino/host")
local sqlite = require("@fino/sqlite")
local ctx = host.arguments(...)

local function fails(message: string, run: () -> ())
    local ok, err = pcall(run)
    assert(not ok and string.find(tostring(err), message, 1, true), tostring(err))
end

sqlite.with_open(ctx, ":memory:", function(db)
    local result = db:query([[
        SELECT 'Ada' AS name, 36 AS age, 1.5 AS "the size", NULL AS note, x'00' AS raw,
            9007199254740991 AS safe, 9007199254740992 AS large, -9007199254740993 AS low
    ]])
    local rows: {sqlite.Record} = sqlite.records(result)
    local row = rows[1]
    assert(#rows == 1 and #result.columns == 8 and result.rows[1][1] == "Ada", "the result changed")
    local name: string = assert(sqlite.text(row.name))
    local age: number = assert(sqlite.number(row.age))
    local size: number = sqlite.number(row["the size"]) or 0
    assert(name == "Ada" and age == 36 and size == 1.5)
    assert(sqlite.number(row.safe) == 9007199254740991)

    assert(sqlite.is_null(row.note) and sqlite.is_null(sqlite.null))
    assert(sqlite.text(row.note) == nil and sqlite.number(row.note) == nil)
    for _, cell in {row.name, row.age, row.raw, row.large} do
        assert(not sqlite.is_null(cell))
    end
    fails("sqlite.text: expected a string or NULL, got a number", function() sqlite.text(row.age) end)
    fails("sqlite.text: expected a string or NULL, got a buffer", function() sqlite.text(row.raw) end)
    fails("sqlite.text: expected a string or NULL, got the integer 9007199254740992", function() sqlite.text(row.large) end)
    fails("sqlite.number: expected a number or NULL, got a string", function() sqlite.number(row.name) end)
    fails("sqlite.number: a number cannot hold the integer 9007199254740992 exactly", function() sqlite.number(row.large) end)
    fails("the integer -9007199254740993 exactly", function() sqlite.number(row.low) end)
    -- A script can write a small integer in the same form.
    assert(sqlite.number(sqlite.integer("5")) == 5 and sqlite.number(sqlite.integer("-9007199254740991")) == -9007199254740991)
    fails('sqlite.number: "5.5" is not a whole number', function() sqlite.number(sqlite.integer("5.5")) end)
    for _, read in {sqlite.is_null, sqlite.text, sqlite.number} :: {(sqlite.Value) -> unknown} do
        fails("got nil. A row has no column with that name", function() read(row.nmae) end)
    end

    -- The names are checked before the rows, so an empty table shows the mistake too.
    fails('two columns are named "id"', function() sqlite.records(db:query("SELECT 1 AS id, 2 AS id WHERE 0")) end)
    assert(#sqlite.records(db:query("SELECT 1 AS id WHERE 0")) == 0)
    local cased = sqlite.records(db:query("SELECT 1 AS id, 2 AS ID"))[1]
    assert(cased.id == 1 and cased.ID == 2)
end)
print("read")
"#,
    )?;
    for arguments in [&["check"][..], &[][..]] {
        let output = Command::new(FINO).args(arguments).arg(&script).output()?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{arguments:?}: {stderr}");
    }

    // The checker sees that a cell can be NULL and keeps the two types apart.
    for line in [
        "local value: string = sqlite.text(cell)",
        "local value: number = sqlite.number(cell)",
        "local value: number? = sqlite.text(cell)",
        "sqlite.records({cell})",
    ] {
        std::fs::write(
            &script,
            format!(
                "--!strict\nlocal sqlite = require(\"@fino/sqlite\")\nlocal cell: sqlite.Value = sqlite.null\n{line}\n"
            ),
        )?;
        let output = Command::new(FINO).arg("check").arg(&script).output()?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{line}: accepted");
        assert!(stderr.contains("records.luau:4"), "{line}: {stderr}");
    }
    Ok(())
}

/// Runs a script on a new database file, then counts its rows through another connection.
fn returning(script: &str) -> Result<i64, Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let disk = root.path().join("returning.sqlite3");
    let other = Connection::open(&disk)?;
    other.execute_batch(
        "CREATE TABLE entries (id INTEGER PRIMARY KEY, name TEXT UNIQUE);
         INSERT INTO entries VALUES (1, 'one'), (2, 'two')",
    )?;
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, Default::default())?;
    sqlite::install(&lua, &ctx)?;
    lua.load(
        r#"
        local ctx, path, body = ...
        function fails(text, run, ...)
            local ok, err = pcall(run, ...)
            assert(not ok and string.find(tostring(err), text, 1, true), tostring(err))
        end
        function count(db) return db:query("SELECT count(*) FROM entries").rows[1][1] end
        ctx.sqlite.with_open(path, function(db) body(db, ctx, path) end)
        "#,
    )
    .call::<()>((
        ctx,
        disk.to_str().unwrap(),
        lua.load(script).into_function()?,
    ))?;
    other.busy_timeout(Duration::ZERO)?;
    // No lock is left behind.
    other.execute_batch("BEGIN EXCLUSIVE; COMMIT")?;
    Ok(other.query_row("SELECT count(*) FROM entries", [], |row| row.get(0))?)
}

#[test]
fn a_write_with_returning_gives_its_rows_and_is_saved() -> Result<(), Box<dyn std::error::Error>> {
    let rows = returning(
        r#"
        local db, ctx, path = ...
        local function exercise(handle, name)
            local added = handle:query("INSERT INTO entries (name) VALUES (?), (?) RETURNING id AS key, name",
                {name, name .. "2"})
            assert(table.concat(added.columns, ",") == "key,name" and #added.rows == 2)
            local id = added.rows[1][1]
            assert(added.rows[1][2] == name and added.rows[2][1] == id + 1)
            local changed = handle:query("UPDATE entries SET name = name || '!' WHERE id >= ? RETURNING name", {id})
            assert(#changed.rows == 2 and changed.rows[1][1] == name .. "!")
            local removed = handle:query("DELETE FROM entries WHERE id = ? RETURNING *", {id})
            assert(#removed.rows == 1 and #removed.columns == 2 and removed.rows[1][1] == id)
            local none = handle:query("DELETE FROM entries WHERE id = -1 RETURNING id")
            assert(#none.rows == 0 and none.columns[1] == "id")
            local upsert = "INSERT INTO entries VALUES (?, ?) ON CONFLICT (id) DO UPDATE SET name = excluded.name RETURNING name"
            assert(handle:query(upsert, {1, name}).rows[1][1] == name)
        end
        exercise(db, "alone")
        db:transaction(function(tx) exercise(tx, "inside") end)
        -- A transaction that fails undoes the statement with everything else.
        fails("stop", db.transaction, db, function(tx)
            tx:query("DELETE FROM entries RETURNING id")
            error("stop")
        end)
        local many = db:query("WITH RECURSIVE n(i) AS (SELECT 100 UNION ALL SELECT i + 1 FROM n WHERE i < 5099) \
            INSERT INTO entries (id) SELECT i FROM n RETURNING id")
        assert(#many.rows == 5000)
        local function refuses(handle)
            fails("or a write with RETURNING. Use execute", handle.query, handle, "DELETE FROM entries")
            fails("statement without results", handle.execute, handle, "DELETE FROM entries RETURNING id")
        end
        refuses(db)
        db:transaction(refuses)
        for _, sql in {"EXPLAIN DELETE FROM entries", "EXPLAIN QUERY PLAN DELETE FROM entries RETURNING id"} do
            local before = count(db)
            assert(#db:query(sql).columns > 0 and count(db) == before, sql)
            db:transaction(function(tx) assert(#tx:query(sql).columns > 0 and count(tx) == before, sql) end)
            ctx.sqlite.with_read_only(path, function(reader)
                fails("on a read-only connection", reader.query, reader, sql)
            end)
        end
        fails("not authorized", db.query, db, "PRAGMA user_version = 3")
        fails("not authorized", db.query, db, "SAVEPOINT fino_statement")
        for _, sql in {"PRAGMA user_version", "ATTACH 'x' AS x", "BEGIN"} do
            fails("not authorized", db.query, db, "EXPLAIN " .. sql)
        end
        "#,
    )?;
    assert_eq!(rows, 5004);
    Ok(())
}

#[test]
fn a_write_whose_rows_cannot_be_read_is_undone() -> Result<(), Box<dyn std::error::Error>> {
    let rows = returning(
        r#"
        local db, ctx = ...
        -- The second row is text that is not UTF-8. SQLite has made both changes by then.
        local broken = "INSERT INTO entries (name) VALUES ('fine'), (CAST(x'ff' AS TEXT)) RETURNING name"
        fails("utf-8", db.query, db, broken)
        assert(count(db) == 2)
        db:transaction(function(tx)
            tx:execute("INSERT INTO entries (name) VALUES ('before')")
            fails("utf-8", tx.query, tx, broken)
            assert(count(tx) == 3, "the savepoint kept the earlier insert")
            fails("UNIQUE", tx.query, tx, "INSERT OR FAIL INTO entries (name) VALUES ('new'), ('one') RETURNING id")
            assert(count(tx) == 3)
            tx:query("INSERT INTO entries (name) VALUES ('after') RETURNING id")
        end)
        fails("UNIQUE", db.query, db, "INSERT OR FAIL INTO entries (name) VALUES ('new'), ('one') RETURNING id")
        assert(count(db) == 4)
        -- A conflict that ends the script's transaction still does.
        fails("already rolled back", db.transaction, db, function(tx)
            tx:execute("DELETE FROM entries")
            fails("UNIQUE", tx.query, tx, "INSERT OR ROLLBACK INTO entries VALUES (9, 'a'), (9, 'b') RETURNING id")
            tx:query("INSERT INTO entries (name) VALUES ('late') RETURNING id")
        end)
        assert(count(db) == 4)
        -- A constraint that SQLite checks at the commit.
        db:execute("CREATE TABLE children (entry REFERENCES entries (id) DEFERRABLE INITIALLY DEFERRED)")
        fails("FOREIGN KEY", db.query, db, "INSERT INTO children VALUES (99) RETURNING entry")
        assert(db:query("SELECT count(*) FROM children").rows[1][1] == 0)
        db:query("INSERT INTO children VALUES (1) RETURNING entry")
        "#,
    )?;
    assert_eq!(rows, 4);
    Ok(())
}

#[test]
fn a_deadline_undoes_a_running_write_with_returning() -> Result<(), Box<dyn std::error::Error>> {
    let endless = "WITH RECURSIVE n(i) AS (SELECT 100 UNION ALL SELECT i + 1 FROM n) \
                   INSERT INTO entries (id) SELECT i FROM n RETURNING id";
    let rows = returning(&format!(
        r#"
        local db, ctx = ...
        fails("deadline exceeded", ctx.task.with_timeout, 0.05, function() db:query("{endless}") end)
        assert(count(db) == 2)
        fails("deadline exceeded", ctx.task.with_timeout, 0.05, function()
            db:transaction(function(tx)
                tx:execute("DELETE FROM entries")
                tx:query("{endless}")
            end)
        end)
        assert(count(db) == 2)
        "#
    ))?;
    assert_eq!(rows, 2);
    Ok(())
}

#[test]
fn execute_counts_only_the_rows_that_its_own_statement_changed()
-> Result<(), Box<dyn std::error::Error>> {
    let lua = Lua::new();
    let script = lua
        .load(
            r#"
        local db = ...
        local function exercise(handle)
            local function count(expected, sql, args)
                -- Leave a count of three behind, which SQLite keeps for later statements.
                assert(handle:execute("UPDATE three SET n = n") == 3)
                local got = handle:execute(sql, args)
                assert(got == expected, `{sql}: {got}, not {expected}`)
            end
            -- Statements that change no rows.
            count(0, "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT UNIQUE, n INTEGER DEFAULT 0)")
            count(0, "CREATE TABLE IF NOT EXISTS t (id)")
            count(0, "CREATE TABLE copy AS SELECT * FROM three")
            count(0, "CREATE INDEX by_n ON t (n)")
            count(0, "CREATE VIEW names AS SELECT name FROM t")
            count(0, "ALTER TABLE t ADD COLUMN extra")
            count(0, "ALTER TABLE t DROP COLUMN extra")
            count(0, "REINDEX")
            count(0, "ANALYZE")
            count(0, "DROP TABLE IF EXISTS missing")
            count(0, "DROP TABLE copy")
            count(0, "UPDATE t SET n = 1")
            count(0, "DELETE FROM t")
            count(0, "INSERT INTO t (name) SELECT 'x' WHERE 0")
            -- Dropping a table that others refer to deletes its rows first.
            count(0, "CREATE TABLE parent (id INTEGER PRIMARY KEY)")
            count(0, "CREATE TABLE child (parent REFERENCES parent (id) ON DELETE CASCADE)")
            count(2, "INSERT INTO parent VALUES (1), (2)")
            count(4, "INSERT INTO child VALUES (1), (1), (1), (2)")
            count(1, "DELETE FROM parent WHERE id = 1") -- not the three rows that the foreign key deletes
            count(0, "DROP TABLE parent")

            -- Statements that change rows, also after comments and in any case.
            count(2, "INSERT INTO t (name) VALUES (?), (?)", {"a", "b"})
            count(1, "insert into t (name) values ('c')")
            count(1, "\u{feff}-- note\n/* note */ ; INSERT INTO t (name) VALUES ('d')")
            count(4, "UPDATE t SET n = n") -- a row counts also when its values stay the same
            count(1, "WITH picked AS (SELECT 'e' AS name) INSERT INTO t (name) SELECT name FROM picked")
            count(2, "WITH picked AS (SELECT 'd' AS name UNION SELECT 'e') DELETE FROM t WHERE name IN (SELECT name FROM picked)")
            count(1, "INSERT OR IGNORE INTO t (name) VALUES ('a'), ('d')")
            count(0, "INSERT OR IGNORE INTO t (name) VALUES ('a')")
            count(1, "REPLACE INTO t (name) VALUES ('a')") -- not the row that it replaces
            count(1, "INSERT OR REPLACE INTO t (name) VALUES ('a')")
            local upsert = "INSERT INTO t (name) VALUES ('a'), ('z') ON CONFLICT (name) "
            count(2, upsert .. "DO UPDATE SET n = n + 1")
            count(0, upsert .. "DO NOTHING")

            -- Only the direct changes count, not those of a trigger.
            count(0, "CREATE TABLE log (name)")
            count(0, "CREATE TRIGGER t_log AFTER INSERT ON t BEGIN INSERT INTO log VALUES (new.name), (new.name); END")
            count(1, "INSERT INTO t (name) VALUES ('logged')")
            count(2, "DELETE FROM log")
            count(0, "CREATE TRIGGER names_insert INSTEAD OF INSERT ON names BEGIN INSERT INTO t (name) VALUES (new.name); END")
            count(0, "INSERT INTO names VALUES ('through the view')")
            count(1, "DELETE FROM t WHERE name = 'through the view'")
            count(0, "DROP TRIGGER t_log")
            count(6, "DELETE FROM t")

            -- The SQL function still sees the last statement that changed rows.
            handle:execute("UPDATE three SET n = n")
            handle:execute("CREATE TABLE later (n)")
            handle:execute("INSERT INTO later VALUES (changes())")
            assert(handle:query("SELECT n FROM later").rows[1][1] == 3)
            for _, name in {"t", "child", "log", "later"} do
                count(0, "DROP TABLE " .. name)
            end
            count(0, "DROP VIEW names")
        end
        db:execute("CREATE TABLE three (n)")
        db:execute("INSERT INTO three VALUES (1), (2), (3)")
        exercise(db)
        db:transaction(exercise)
    "#,
        )
        .into_function()?;
    let db = Connection::open_in_memory()?;
    sqlite::with_connection(&lua, db, |db| script.call::<()>(db))?;
    Ok(())
}

/// Runs a script with `ctx`, `fails` and the paths of two new files, and returns
/// the names that each file holds afterwards.
fn two_files(script: &str) -> Result<[Vec<String>; 2], Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let paths = ["a.sqlite3", "b.sqlite3"].map(|name| root.path().join(name));
    for path in &paths {
        Connection::open(path)?.execute_batch("CREATE TABLE names (name TEXT)")?;
    }
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, Default::default())?;
    sqlite::install(&lua, &ctx)?;
    lua.load(
        r#"
        local ctx, first, second, body = ...
        function fails(text, run, ...)
            local ok, err = pcall(run, ...)
            assert(not ok and string.find(tostring(err), text, 1, true), tostring(err))
        end
        function add(handle, name) handle:execute("INSERT INTO names VALUES (?)", {name}) end
        ctx.sqlite.with_open(first, function(a)
            ctx.sqlite.with_open(second, function(b) body(a, b, ctx) end)
        end)
        "#,
    )
    .call::<()>((
        ctx,
        paths[0].to_str(),
        paths[1].to_str(),
        lua.load(script).into_function()?,
    ))?;
    let mut names = [Vec::new(), Vec::new()];
    for (path, names) in paths.iter().zip(&mut names) {
        let file = Connection::open(path)?;
        file.busy_timeout(Duration::ZERO)?;
        // No lock is left behind.
        file.execute_batch("BEGIN EXCLUSIVE; COMMIT")?;
        let mut statement = file.prepare("SELECT name FROM names ORDER BY rowid")?;
        *names = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
    }
    Ok(names)
}

#[test]
fn transactions_on_two_files_commit_and_roll_back_on_their_own()
-> Result<(), Box<dyn std::error::Error>> {
    let names = two_files(
        r#"
        local a, b = ...
        local result = a:transaction(function(outer)
            add(outer, "both")
            return b:transaction(function(inner)
                add(inner, "both")
                -- Each callback argument still writes to its own file.
                add(outer, "from inside")
                return "returned"
            end, {mode = "immediate"})
        end, {mode = "immediate"})
        assert(result == "returned")

        local refused = {code = "inner"}
        a:transaction(function(outer)
            add(outer, "only the inner fails")
            local ok, err = pcall(b.transaction, b, function(inner)
                add(inner, "lost")
                error(refused)
            end)
            assert(not ok and err == refused)
            add(outer, "after the inner error")
        end)

        local stopped = {code = "outer"}
        local ok, err = pcall(a.transaction, a, function(outer)
            add(outer, "lost")
            b:transaction(function(inner) add(inner, "only the outer fails") end)
            error(stopped)
        end)
        assert(not ok and err == stopped)

        -- An error that nobody catches undoes both.
        fails("both stop", a.transaction, a, function(outer)
            add(outer, "lost")
            b:transaction(function(inner)
                add(inner, "lost")
                error("both stop")
            end)
        end)
        "#,
    )?;
    let expected: [&[&str]; 2] = [
        &[
            "both",
            "from inside",
            "only the inner fails",
            "after the inner error",
        ],
        &["both", "only the outer fails"],
    ];
    assert_eq!(names, expected);
    Ok(())
}

#[test]
fn a_connection_inside_its_own_transaction_names_the_callback_argument()
-> Result<(), Box<dyn std::error::Error>> {
    let names = two_files(
        r#"
        local a, b = ...
        local busy = "Use the argument of the db:transaction callback"
        local function refused(db)
            fails(busy, function() db:query("SELECT 1") end)
            fails(busy, function() db:execute("DELETE FROM names") end)
            fails(busy, function() db:transaction(function() error("ran") end) end)
            fails(busy, function() db:user_version() end)
            fails(busy, function() db:journal_mode() end)
            fails(busy, function() db:set_journal_mode("wal") end)
        end
        a:transaction(function(tx)
            add(tx, "kept")
            refused(a)
            coroutine.wrap(refused)(a)
            -- An error in another connection's transaction does not end this one.
            pcall(b.transaction, b, function()
                refused(a)
                refused(b)
                error("inner")
            end)
            refused(a)
            add(b, "free")
            add(tx, "also kept")
        end)
        add(a, "usable again")
        a:execute("CREATE UNIQUE INDEX unique_names ON names (name)")
        fails("already rolled back", a.transaction, a, function(tx)
            fails("UNIQUE", tx.execute, tx, "INSERT OR ROLLBACK INTO names VALUES ('kept')")
            -- SQLite has no transaction any more, but the callback still runs.
            refused(a)
        end)
        fails("stop", a.transaction, a, function() error("stop") end)
        add(a, "usable after an error")
        "#,
    )?;
    let expected: [&[&str]; 2] = [
        &["kept", "also kept", "usable again", "usable after an error"],
        &["free"],
    ];
    assert_eq!(names, expected);
    Ok(())
}

#[test]
fn another_task_cannot_use_a_connection_whose_transaction_waits()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let script = root.path().join("tasks.luau");
    std::fs::write(
        &script,
        r#"--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local sqlite = require("@fino/sqlite")
local task = require("@fino/task")
local ctx = host.arguments(...)

sqlite.with_open(ctx, "a.db", function(a)
    sqlite.with_open(ctx, "b.db", function(b)
        for _, db in {a, b} do
            db:execute("CREATE TABLE names (name TEXT)")
        end
        a:transaction(function(outer)
            local refused = 0
            task.scope(ctx, function(scope)
                scope.spawn(function()
                    outer:execute("INSERT INTO names VALUES ('before')")
                    scope.wait(0.05)
                    outer:execute("INSERT INTO names VALUES ('after')")
                end)
                scope.spawn(function()
                    local ok, err = pcall(function() a:query("SELECT 1") end)
                    assert(not ok and string.find(tostring(err), "Use the argument of the db:transaction callback", 1, true), tostring(err))
                    refused += 1
                    b:transaction(function(inner) inner:execute("INSERT INTO names VALUES ('task')") end)
                end)
            end)
            assert(refused == 1)
        end)
        -- A time limit inside both undoes both.
        local ok, err = pcall(function()
            a:transaction(function(outer)
                outer:execute("DELETE FROM names")
                b:transaction(function(inner)
                    inner:execute("DELETE FROM names")
                    task.with_timeout(ctx, 0.02, function() while true do end end)
                end)
            end)
        end)
        assert(not ok and string.find(tostring(err), "deadline", 1, true), tostring(err))
        for _, db in {a, b} do
            print(db:query("SELECT group_concat(name) FROM names").rows[1][1])
        end
        a:transaction(function(outer)
            outer:execute("DELETE FROM names")
            b:transaction(function(inner)
                inner:execute("DELETE FROM names")
                process.exit(ctx, 7, "stopped")
            end)
        end)
    end)
end)
"#,
    )?;
    let checked = Command::new(FINO).arg("check").arg(&script).output()?;
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let output = Command::new(FINO)
        .arg(&script)
        .current_dir(root.path())
        .output()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(7), "{stderr}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        "before,after\ntask\n"
    );
    assert_eq!(stderr.trim_end(), "stopped");
    for (file, rows) in [("a.db", 2), ("b.db", 1)] {
        let count: i64 = Connection::open(root.path().join(file))?.query_row(
            "SELECT count(*) FROM names",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(count, rows, "{file}");
    }
    Ok(())
}

#[test]
fn full_text_tables_can_be_written_searched_and_dropped() -> Result<(), Box<dyn std::error::Error>>
{
    let root = tempfile::tempdir()?;
    let disk = root.path().join("text.sqlite3");
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, Default::default())?;
    sqlite::install(&lua, &ctx)?;
    lua.load(
        r#"
        local ctx, path = ...
        local function hits(handle, name, word)
            local titles = {}
            for _, row in handle:query(`SELECT title FROM {name} WHERE {name} MATCH ? ORDER BY title`, {word}).rows do
                table.insert(titles, row[1])
            end
            return table.concat(titles, ",")
        end
        local function exercise(handle)
            local function count(expected, sql, ...)
                local got = handle:execute(sql, ...)
                assert(got == expected, `{sql}: {got}, not {expected}`)
            end
            count(0, "CREATE VIRTUAL TABLE t USING fts5(title, body, tokenize = 'porter unicode61')")
            count(3, "INSERT INTO t VALUES ('a', 'run the tests'), ('b', 'running far away, or just a short run'), ('c', 'sleep')")
            assert(handle:query("SELECT last_insert_rowid()").rows[1][1] == 3)
            assert(hits(handle, "t", "runs") == "a,b")
            local best = handle:query("SELECT title, snippet(t, 1, '[', ']', '...', 3), typeof(bm25(t)) FROM t WHERE t MATCH 'test' ORDER BY rank").rows[1]
            assert(best[1] == "a" and best[2] == "run the [tests]" and best[3] == "real", best[2])
            count(1, "UPDATE t SET body = 'sleep' WHERE title = 'a'")
            assert(hits(handle, "t", "sleep") == "a,c")
            count(2, "DELETE FROM t WHERE t MATCH 'sleep'")
            count(0, "UPDATE t SET body = 'x' WHERE t MATCH 'sleep'")
            for _, command in {"rebuild", "optimize", "integrity-check"} do
                count(1, "INSERT INTO t (t) VALUES (?)", {command})
            end
            count(1, "INSERT INTO t (t, rank) VALUES ('rank', 'bm25(10.0, 5.0)')")
            count(0, "CREATE VIRTUAL TABLE terms USING fts5vocab(t, row)")
            assert(handle:query("SELECT doc FROM terms WHERE term = 'run'").rows[1][1] == 1)
            count(0, "DROP TABLE terms")
            count(0, "ALTER TABLE t RENAME TO moved")
            assert(hits(handle, "moved", "far") == "b")
            count(0, "DROP TABLE moved")

            -- An index over an ordinary table, filled by a trigger.
            count(0, "CREATE TABLE pages (id INTEGER PRIMARY KEY, title, body)")
            count(1, "INSERT INTO pages VALUES (1, 'first', 'tea')")
            count(0, "CREATE VIRTUAL TABLE i USING fts5(title, body, content = 'pages', content_rowid = 'id')")
            count(1, "INSERT INTO i (i) VALUES ('rebuild')")
            count(0, "CREATE TRIGGER fill AFTER INSERT ON pages BEGIN INSERT INTO i (rowid, title, body) VALUES (new.id, new.title, new.body); END")
            count(1, "INSERT INTO pages VALUES (2, 'second', 'more tea')")
            assert(hits(handle, "i", "tea") == "first,second")
            count(1, "INSERT INTO i (i) VALUES ('delete-all')")
            assert(hits(handle, "i", "tea") == "")
            count(0, "DROP TABLE i")
            count(0, "DROP TABLE pages")

            for _, module in {"fts3", "fts4"} do
                count(0, `CREATE VIRTUAL TABLE old USING {module}(title, body, tokenize=porter)`)
                count(2, "INSERT INTO old VALUES ('a', 'running'), ('b', 'sleep')")
                assert(hits(handle, "old", "run") == "a")
                count(1, "INSERT INTO old (old) VALUES ('optimize')")
                count(0, "DROP TABLE old")
            end
            count(0, "CREATE VIRTUAL TABLE boxes USING rtree(id, x0, x1)")
            count(2, "INSERT INTO boxes VALUES (1, 0, 1), (2, 5, 6)")
            assert(handle:query("SELECT id FROM boxes WHERE x1 > 5").rows[1][1] == 2)
            count(1, "DELETE FROM boxes WHERE id = 1")
            count(0, "DROP TABLE boxes")
        end
        for _, file in {":memory:", path} do
            ctx.sqlite.with_open(file, function(db)
                exercise(db)
                db:transaction(exercise)
                assert(db:query("SELECT count(*) FROM sqlite_schema WHERE name <> 'sqlite_stat1'").rows[1][1] == 0)
            end)
        end

        ctx.sqlite.with_open(path, function(db)
            db:execute("CREATE VIRTUAL TABLE t USING fts5(title, body)")
            db:execute("INSERT INTO t VALUES ('kept', 'word')")
            assert(not pcall(db.transaction, db, function(tx)
                tx:execute("INSERT INTO t VALUES ('undone', 'word')")
                assert(hits(tx, "t", "word") == "kept,undone")
                error("stop")
            end))
            assert(hits(db, "t", "word") == "kept")
            -- A row that cannot be read undoes the write, with its index.
            assert(not pcall(function()
                db:query("INSERT INTO t VALUES ('undone', 'word') RETURNING CAST(x'ff' AS TEXT)")
            end))
            assert(hits(db, "t", "word") == "kept")
            -- The index of this connection follows a write of another one.
            ctx.sqlite.with_open(path, function(other) other:execute("INSERT INTO t VALUES ('other', 'word')") end)
            assert(hits(db, "t", "word") == "kept,other")

            local endless = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) INSERT INTO t SELECT 'late', 'word' FROM n"
            local ok, err = pcall(ctx.task.with_timeout, 0.1, function() db:execute(endless) end)
            assert(not ok and string.find(tostring(err), "deadline exceeded", 1, true), tostring(err))
            assert(hits(db, "t", "word") == "kept,other")
            db:execute("INSERT INTO t (t) VALUES ('integrity-check')")
        end)
        ctx.sqlite.with_snapshot(path, function(copy)
            copy:execute("DELETE FROM t WHERE title = 'other'")
            assert(hits(copy, "t", "word") == "kept")
        end)
        ctx.sqlite.with_read_only(path, function(reader)
            assert(hits(reader, "t", "word") == "kept,other")
            for _, sql in {"INSERT INTO t (t) VALUES ('optimize')", "DELETE FROM t RETURNING title"} do
                assert(not pcall(function() reader:query(sql) end), sql)
            end
        end)
    "#,
    )
    .call::<()>((ctx, disk.to_str()))?;
    Ok(())
}

#[test]
fn full_text_tables_open_no_pragma_function_or_internal_table_to_a_script()
-> Result<(), Box<dyn std::error::Error>> {
    let lua = Lua::new();
    let script = lua
        .load(
            r#"
        local db = ...
        db:execute("CREATE VIRTUAL TABLE t USING fts5(x)")
        db:execute("INSERT INTO t VALUES ('word')")
        db:execute("CREATE VIRTUAL TABLE old USING fts4(x)")
        db:execute("CREATE VIRTUAL TABLE boxes USING rtree(id, x0, x1)")
        db:execute("CREATE VIEW sizes AS SELECT page_size FROM pragma_page_size")
        local address = buffer.create(8)
        local function exercise(handle)
            local function refused(reason, sql, ...)
                for _, method in {"query", "execute"} do
                    local ok, err = pcall(handle[method], handle, sql, ...)
                    assert(not ok and string.find(tostring(err), reason, 1, true), `{method} {sql}: {err}`)
                end
            end
            local function denied(sql, ...)
                local ok, err = pcall(handle.query, handle, sql, ...)
                local text = tostring(err)
                -- SQLite uses the second text for an error inside a virtual table.
                assert(not ok and (string.find(text, "not authorized", 1, true) or string.find(text, "authorization denied", 1, true)), `{sql}: {err}`)
            end
            for _, name in {"data_version", "page_size", "user_version", "journal_mode", "synchronous"} do
                for _, prefix in {"", "main.", "'main'.", "temp."} do
                    refused("not authorized", `PRAGMA {prefix}{name}`)
                    refused("not authorized", `EXPLAIN PRAGMA {prefix}{name}`)
                end
                refused("not authorized", `PRAGMA main.{name} = 1`)
                refused("not authorized", `/* note */ ; pragma main.{name}(1)`)
                denied(`SELECT * FROM pragma_{name}`)
                -- Together with a search, which makes FTS5 read its PRAGMA.
                denied(`SELECT * FROM t, pragma_{name} WHERE t MATCH 'word'`)
                denied(`SELECT x FROM t WHERE t MATCH 'word' AND EXISTS (SELECT 1 FROM pragma_{name})`)
            end
            denied("SELECT * FROM PRAGMA_page_size WHERE schema = 'main'")
            denied("SELECT * FROM pragma_page_size('main')")
            denied("SELECT * FROM sizes")
            denied("SELECT * FROM pragma_table_info('t')")
            denied("SELECT fts3_tokenizer('simple')")
            denied("SELECT FTS3_Tokenizer(?)", {"simple"})
            denied("SELECT fts3_tokenizer(?, ?)", {"mine", address})
            for _, name in {"t_data", "t_content", "t_config", "old_content", "old_segments", "boxes_node"} do
                refused("may not be modified", `DELETE FROM {name}`)
                refused("may not be dropped", `DROP TABLE {name}`)
            end
            assert(#handle:query("SELECT x FROM t WHERE t MATCH 'word'").rows == 1)
        end
        exercise(db)
        db:transaction(exercise)

        -- FTS5 reads the view with its own statement, and keeps it for the next call.
        db:execute("CREATE VIEW content AS SELECT 1 AS id, page_size AS x FROM pragma_page_size WHERE schema = 'main'")
        db:execute("CREATE VIRTUAL TABLE outside USING fts5(x, content = 'content', content_rowid = 'id')")
        db:execute("INSERT INTO outside (rowid, x) VALUES (1, 'word')")
        for _ = 1, 3 do
            assert(not pcall(function() db:query("SELECT x FROM outside WHERE outside MATCH 'word'") end))
        end
    "#,
        )
        .into_function()?;
    sqlite::with_connection(&lua, Connection::open_in_memory()?, |db| {
        script.call::<()>(db)
    })?;
    Ok(())
}

/// Temporary, for #415: measures the lock wait on the Windows job. It always
/// panics so that the job shows what it printed. Remove before review.
#[cfg(windows)]
#[test]
fn temporary_measurement_of_the_lock_wait() -> Result<(), Box<dyn std::error::Error>> {
    const HELD: Duration = Duration::from_millis(300);
    const PARTS: [&str; 10] = [
        "release began",
        "release finished",
        "database opened",
        "transaction began",
        "call returned",
        "sleep (start to release began)",
        "commit (release began to finished)",
        "open (start to database opened)",
        "wait (release finished to transaction began)",
        "rest (transaction began to call returned)",
    ];
    let lua = Lua::new();
    let ctx = lock_context(&lua)?;
    let work = lua
        .load(
            r#"
        local ctx, path, opened, began = ...
        return ctx.sqlite.with_open(path, function(db)
            opened()
            return db:transaction(function(tx)
                began()
                local seen = tx:query("SELECT count(*) FROM visits").rows[1][1]
                tx:execute("INSERT INTO visits VALUES ('script', ?1)", {seen})
                return seen
            end, {mode = "immediate"})
        end)
    "#,
        )
        .into_function()?;
    let mark = |slot: &Arc<OnceLock<Instant>>| {
        let slot = Arc::clone(slot);
        lua.create_function(move |_, ()| {
            slot.set(Instant::now()).unwrap();
            Ok(())
        })
    };

    let mut slowest = [[Duration::ZERO; PARTS.len()]; 2];
    let deadline = Instant::now() + Duration::from_secs(50);
    'runs: for run in 0..40 {
        for (mode, journal) in ["DELETE", "WAL"].into_iter().enumerate() {
            if Instant::now() > deadline {
                println!("stopped for time before run {run} {journal}");
                break 'runs;
            }
            let root = tempfile::tempdir()?;
            let disk = visits_database(root.path(), journal)?;
            let (opened, began) = (Arc::default(), Arc::default());
            let (mark_opened, mark_began) = (mark(&opened)?, mark(&began)?);
            let holder = hold_write_lock(&disk, "BEGIN IMMEDIATE")?;

            let released = release_after(holder, HELD);
            let started = Instant::now();
            let seen: fino::mlua::Result<i64> =
                work.call((&ctx, disk.to_str().unwrap(), mark_opened, mark_began));
            let returned = started.elapsed();
            let (releasing, done) = released.join().unwrap();

            let at = |time: Instant| time.duration_since(started);
            let releasing = at(releasing);
            let done = at(done);
            // A call that failed can have no time for these two.
            let opened = opened.get().map_or(Duration::ZERO, |&time| at(time));
            let began = began.get().map_or(Duration::ZERO, |&time| at(time));
            let parts = [
                releasing,
                done,
                opened,
                began,
                returned,
                releasing,
                done.saturating_sub(releasing),
                opened,
                began.saturating_sub(done),
                returned.saturating_sub(began),
            ];
            println!(
                "run {run} {journal}: release began {releasing:?}, release finished {done:?}, \
                 database opened {opened:?}, transaction began {began:?}, \
                 call returned {returned:?}, {seen:?}"
            );
            for (worst, part) in slowest[mode].iter_mut().zip(parts) {
                *worst = (*worst).max(part);
            }
        }
    }
    for (journal, worst) in ["DELETE", "WAL"].into_iter().zip(slowest) {
        for (name, time) in PARTS.iter().zip(worst) {
            println!("slowest {journal} {name}: {time:?}");
        }
    }
    panic!("temporary measurement for #415: the times are above");
}
