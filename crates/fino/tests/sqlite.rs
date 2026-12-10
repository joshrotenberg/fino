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
