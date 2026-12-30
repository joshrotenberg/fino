#![cfg(feature = "sqlite")]

use std::{
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

use fino::{
    InterruptHandle, load_module,
    mlua::{Function, Lua, Value},
    sqlite::{self, Connection},
};

/// Luau's native print and the piped REPL write through text-mode stdout,
/// which ends lines with CRLF on Windows (#213). Compare against LF there.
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
            assert(not pcall(function() db:query("DELETE FROM entries RETURNING value") end))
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
                let payload =
                    serde_json::json!({"id": id, "type": "commandExecution", "output": body});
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
