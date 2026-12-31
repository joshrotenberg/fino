#![cfg(all(windows, feature = "sqlite"))]
//! Permissions, temporary files and cleanup behind `sqlite.with_snapshot`.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
};

use fino::{mlua, sqlite};
use mlua::{Function, Lua};

const PARENT: &str = "FINO_SNAPSHOT_TEST_PARENT";
const EVERYONE: &str = "S-1-1-0";
const ERROR_SHARING_VIOLATION: i32 = 32;

/// Sorts about 16 MB of generated text. SQLite sorts about 2 MB in memory before
/// it writes a temporary file, unless temporary data stays in memory.
const LARGE_SORT: &str = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n \
    WHERE i < 40000) SELECT count(*) FROM (SELECT t FROM (SELECT hex(randomblob(200)) AS t \
    FROM n) GROUP BY t)";
/// The same amount in a temporary table, which stays until the connection closes.
const LARGE_TABLE: &str = "CREATE TEMP TABLE spill AS WITH RECURSIVE n(i) AS (SELECT 1 \
    UNION ALL SELECT i + 1 FROM n WHERE i < 40000) SELECT hex(randomblob(200)) AS t FROM n";

type Failure = Box<dyn std::error::Error>;

fn run(command: &mut Command) -> Result<String, Failure> {
    let output = command.output()?;
    if !output.status.success() {
        return Err(format!("{command:?}: {output:?}").into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn powershell(script: &str, path: &Path) -> Result<String, Failure> {
    run(Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("FINO_SNAPSHOT_TEST_PATH", path))
}

fn current_user() -> Result<String, Failure> {
    let script = "[Security.Principal.WindowsIdentity]::GetCurrent().User.Value";
    Ok(powershell(script, Path::new("."))?.trim().to_owned())
}

/// The security identifiers in the access control list, as Windows reports it.
fn grants(path: &Path) -> Result<BTreeSet<String>, Failure> {
    let script = "$ErrorActionPreference = 'Stop'; \
        (Get-Acl -LiteralPath $env:FINO_SNAPSHOT_TEST_PATH).GetAccessRules($true, $true, \
        [Security.Principal.SecurityIdentifier]) | ForEach-Object { $_.IdentityReference.Value }";
    Ok(powershell(script, path)?
        .lines()
        .map(|line| line.trim().to_owned())
        .collect())
}

fn files_below(directory: &Path, found: &mut Vec<PathBuf>) -> Result<(), Failure> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            files_below(&path, found)?;
        } else {
            found.push(path);
        }
    }
    Ok(())
}

/// Changes the parent itself and nothing below it.
fn icacls(parent: &Path, arguments: &[&str]) -> Result<(), Failure> {
    run(Command::new("icacls").arg(parent).args(arguments).arg("/Q")).map(drop)
}

/// A temporary parent below `root` on which everyone has inheritable full access.
fn shared_parent(root: &Path) -> Result<PathBuf, Failure> {
    let parent = root.join("shared");
    fs::create_dir(&parent)?;
    icacls(&parent, &["/grant", &format!("*{EVERYONE}:(OI)(CI)F")])?;
    // The parent has to be broader than the snapshot for the checks to mean anything.
    let probe = parent.join("probe");
    fs::write(&probe, "")?;
    let inherited = grants(&probe)?;
    println!("probe: {inherited:?}");
    assert!(inherited.contains(EVERYONE), "{inherited:?}");
    fs::remove_file(probe)?;
    Ok(parent)
}

/// Run one test of this file in a child process, because the temporary directory
/// is process-wide.
fn run_child(test: &str, parent: &Path) -> Result<(), Failure> {
    let output = Command::new(std::env::current_exe()?)
        .args(["--exact", test, "--nocapture"])
        .env(PARENT, parent)
        .env("TMP", parent)
        .env("TEMP", parent)
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    println!("{stdout}");
    assert!(output.status.success(), "{output:?}");
    // A name that matches no test also succeeds.
    assert!(stdout.contains("1 passed"), "{output:?}");
    Ok(())
}

/// The parent in the child process. Without the variable there is nothing to check.
fn child_parent() -> Result<Option<PathBuf>, Failure> {
    let Some(parent) = std::env::var_os(PARENT).map(PathBuf::from) else {
        return Ok(None);
    };
    assert_eq!(std::env::temp_dir().canonicalize()?, parent.canonicalize()?);
    Ok(Some(parent))
}

/// The current user has full access to both directories. Only the open handle of
/// the snapshot can stop these calls.
fn assert_held_in_place(parent: &Path, directory: &Path) {
    let moved = parent.join("moved");
    let error = fs::rename(directory, &moved).expect_err("renamed the private directory");
    assert_eq!(error.raw_os_error(), Some(ERROR_SHARING_VIOLATION));
    let outside = parent.with_file_name("moved");
    fs::rename(parent, &outside).expect_err("renamed the parent of the private directory");
    assert!(directory.exists() && !moved.exists() && !outside.exists());
}

#[test]
fn child_checks_the_snapshot_under_the_configured_parent() -> Result<(), Failure> {
    let Some(parent) = child_parent()? else {
        return Ok(());
    };
    let user = current_user()?;
    let source_directory = parent.parent().expect("test directory").join("source");
    fs::create_dir(&source_directory)?;

    for (mode, sidecars) in [
        ("DELETE", &["snapshot.db-journal"][..]),
        ("WAL", &["snapshot.db-shm", "snapshot.db-wal"][..]),
    ] {
        let source = source_directory.join(format!("{mode}.db"));
        let writer = sqlite::Connection::open(&source)?;
        writer.query_row(&format!("PRAGMA journal_mode={mode}"), [], |_| Ok(()))?;
        writer.execute_batch("CREATE TABLE data(i); INSERT INTO data VALUES(1)")?;

        let lua = Lua::new();
        let ctx = lua.create_table()?;
        sqlite::install(&lua, &ctx)?;
        let seen: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
        let inspected = seen.clone();
        let below = parent.clone();
        let expected = BTreeSet::from([user.clone()]);
        let inspect = lua.create_function(move |_, ()| {
            let mut files = Vec::new();
            files_below(&below, &mut files)
                .map_err(|error| mlua::Error::runtime(error.to_string()))?;
            for path in files.iter().map(PathBuf::as_path) {
                for path in [path, path.parent().expect("private directory")] {
                    let grants =
                        grants(path).map_err(|error| mlua::Error::runtime(error.to_string()))?;
                    println!("{mode} {}: {grants:?}", path.display());
                    assert_eq!(grants, expected, "{path:?}");
                }
                assert_held_in_place(&below, path.parent().expect("private directory"));
            }
            inspected.borrow_mut().extend(files);
            Ok(())
        })?;

        for fails in [false, true] {
            seen.borrow_mut().clear();
            let work: Function = lua
                .load(
                    r#"
                    local ctx, path, inspect, fails = ...
                    ctx.sqlite.with_snapshot(path, function(db)
                        db:transaction(function(tx)
                            tx:execute("INSERT INTO data VALUES(2)")
                            inspect()
                            if fails then error("declined") end
                        end)
                    end)
                    "#,
                )
                .into_function()?;
            let result = work.call::<()>((&ctx, source.to_str(), &inspect, fails));
            match result {
                Ok(()) => assert!(!fails),
                Err(error) => assert!(fails && error.to_string().contains("declined"), "{error}"),
            }
            let names: BTreeSet<_> = seen
                .borrow()
                .iter()
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            let expected = ["snapshot.db"].iter().chain(sidecars);
            assert_eq!(names, expected.map(|name| name.to_string()).collect());
            assert_eq!(fs::read_dir(&parent)?.count(), 0, "fails = {fails}");
        }
        let rows = writer.query_row("SELECT count(*) FROM data", [], |row| row.get::<_, i64>(0))?;
        assert_eq!(rows, 1, "the source stays unchanged");

        // A copy that never reaches the callback also leaves nothing behind.
        let missing = source_directory.join("missing.db");
        let open: Function = ctx
            .raw_get::<mlua::Table>("sqlite")?
            .raw_get("with_snapshot")?;
        assert!(open.call::<()>((missing.to_str(), &inspect)).is_err());
        assert_eq!(fs::read_dir(&parent)?.count(), 0);
    }
    Ok(())
}

#[test]
fn a_snapshot_under_a_shared_parent_grants_access_to_the_current_user_only() -> Result<(), Failure>
{
    let root = tempfile::tempdir()?;
    let parent = shared_parent(root.path())?;
    run_child(
        "child_checks_the_snapshot_under_the_configured_parent",
        &parent,
    )
}

#[test]
fn a_snapshot_cleans_up_under_a_non_ascii_tmp() -> Result<(), Failure> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("tmp-雪-é");
    fs::create_dir(&directory)?;
    let parent = shared_parent(&directory)?;
    run_child(
        "child_checks_the_snapshot_under_the_configured_parent",
        &parent,
    )?;
    assert_eq!(fs::read_dir(parent)?.count(), 0);
    Ok(())
}

#[test]
fn child_checks_where_temporary_data_goes() -> Result<(), Failure> {
    let Some(parent) = child_parent()? else {
        return Ok(());
    };
    let source = parent.parent().expect("test directory").join("source.db");
    sqlite::Connection::open(&source)?.execute_batch("CREATE TABLE data(i)")?;

    let lua = Lua::new();
    let ctx = lua.create_table()?;
    sqlite::install(&lua, &ctx)?;
    let below = parent.clone();
    let files = lua.create_function(move |_, ()| {
        let mut files = Vec::new();
        files_below(&below, &mut files).map_err(|error| mlua::Error::runtime(error.to_string()))?;
        Ok(files
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect::<Vec<_>>())
    })?;
    // With no permission to add files to the parent, a query that needs a
    // temporary file there fails. The private directory keeps its own list.
    let denied = parent.clone();
    let deny = lua.create_function(move |_, deny: bool| {
        let everyone = format!("*{EVERYONE}");
        let entry = format!("{everyone}:(WD)");
        let arguments = if deny {
            ["/deny", &entry]
        } else {
            ["/remove:d", &everyone]
        };
        icacls(&denied, &arguments).map_err(|error| mlua::Error::runtime(error.to_string()))
    })?;
    lua.load(
        r#"
        local ctx, source, large_sort, large_table, files, deny = ...

        -- An ordinary connection shows that both statements need a file.
        ctx.sqlite.with_open(source, function(db)
            db:execute(large_table)
            local seen = files()
            assert(#seen > 0, "the table needed no temporary file")
            for _, name in seen do
                assert(name:find("^etilqs_"), name)
            end
        end)
        assert(#files() == 0)
        ctx.sqlite.with_open(source, function(db)
            deny(true)
            local sorted = pcall(db.query, db, large_sort)
            deny(false)
            assert(not sorted, "the sort needed no temporary file")
        end)

        ctx.sqlite.with_snapshot(source, function(db)
            for _, sql in {
                "PRAGMA temp_store = FILE",
                "PRAGMA temp_store = DEFAULT",
                "PRAGMA temp_store",
                "PRAGMA temp_store_directory = '.'",
                "SELECT * FROM pragma_temp_store",
                "SELECT * FROM pragma_temp_store('FILE')",
            } do
                assert(not pcall(db.execute, db, sql), sql)
                assert(not pcall(db.query, db, sql), sql)
                db:transaction(function(tx)
                    assert(not pcall(tx.execute, tx, sql), sql)
                    assert(not pcall(tx.query, tx, sql), sql)
                end)
            end
            deny(true)
            local sorted, result = pcall(db.query, db, large_sort)
            deny(false)
            assert(sorted, result)
            assert(result.rows[1][1] == 40000)
            db:execute(large_table)
            db:execute("UPDATE spill SET t = t || 'x'")
            for _, name in files() do
                assert(name:find("^snapshot%.db"), name)
            end
        end)
        assert(#files() == 0)
        "#,
    )
    .call::<()>((
        &ctx,
        source.to_str(),
        LARGE_SORT,
        LARGE_TABLE,
        &files,
        &deny,
    ))?;
    Ok(())
}

#[test]
fn a_snapshot_keeps_temporary_data_out_of_the_shared_parent() -> Result<(), Failure> {
    let root = tempfile::tempdir()?;
    let parent = shared_parent(root.path())?;
    run_child("child_checks_where_temporary_data_goes", &parent)
}
