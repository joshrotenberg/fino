#![cfg(all(windows, feature = "sqlite"))]
//! Permissions and cleanup of the temporary copy behind `sqlite.with_snapshot`.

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

/// Runs in the child process that the test below starts, because the temporary
/// directory is process-wide. Without the variable there is nothing to check.
#[test]
fn child_checks_the_snapshot_under_the_configured_parent() -> Result<(), Failure> {
    let Some(parent) = std::env::var_os(PARENT).map(PathBuf::from) else {
        return Ok(());
    };
    assert_eq!(std::env::temp_dir().canonicalize()?, parent.canonicalize()?);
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
                for path in [path, path.parent().expect("workspace")] {
                    let grants =
                        grants(path).map_err(|error| mlua::Error::runtime(error.to_string()))?;
                    println!("{mode} {}: {grants:?}", path.display());
                    assert_eq!(grants, expected, "{path:?}");
                }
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
    let parent = root.path().join("shared");
    fs::create_dir(&parent)?;
    run(Command::new("icacls").arg(&parent).args([
        "/grant",
        &format!("*{EVERYONE}:(OI)(CI)F"),
        "/Q",
    ]))?;
    // The parent has to be broader than the snapshot for the check to mean anything.
    let probe = parent.join("probe");
    fs::write(&probe, "")?;
    let inherited = grants(&probe)?;
    println!("probe: {inherited:?}");
    assert!(inherited.contains(EVERYONE), "{inherited:?}");
    fs::remove_file(probe)?;

    let output = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "child_checks_the_snapshot_under_the_configured_parent",
            "--nocapture",
        ])
        .env(PARENT, &parent)
        .env("TMP", &parent)
        .env("TEMP", &parent)
        .output()?;
    println!("{}", String::from_utf8_lossy(&output.stdout));
    assert!(output.status.success(), "{output:?}");
    Ok(())
}
