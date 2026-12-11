//! POSIX single-owner journal sessions. The SQLite connection that owns the
//! native lock also runs every transaction after receipt validation.
use std::{
    fs::{self, File},
    io::{self, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    ptr,
};

use mlua::{Error, Function, Lua, MultiValue};
use rusqlite::{Connection, OpenFlags, ffi};

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

// unix-excl keeps an OS process lock until the last SQLite handle closes.
// An exclusive VFS lock also excludes other SQLite handles in this process
// while the caller inspects the unmodified source, before any SQL recovery.
struct ValidationLock<'a> {
    _connection: &'a Connection,
    file: *mut ffi::sqlite3_file,
    unlock: unsafe extern "C" fn(*mut ffi::sqlite3_file, i32) -> i32,
}

impl ValidationLock<'_> {
    fn copy_main(&self, destination: &Path) -> mlua::Result<()> {
        // SAFETY: the connection and its exclusive VFS file are held through this
        // call. SQLite supplies the methods; xFileSize writes one i64, and xRead
        // writes at most the requested bytes into our buffer at each offset.
        let methods = unsafe { &*(*self.file).pMethods };
        let file_size = methods
            .xFileSize
            .ok_or_else(|| Error::runtime("SQLite file has no size method"))?;
        let read = methods
            .xRead
            .ok_or_else(|| Error::runtime("SQLite file has no read method"))?;
        let mut size = 0;
        if unsafe { file_size(self.file, &mut size) } != ffi::SQLITE_OK || size < 0 {
            return Err(Error::runtime("could not size the owned SQLite file"));
        }
        let mut copy = File::create(destination).map_err(Error::external)?;
        let mut buffer = vec![0u8; 64 * 1024];
        let mut offset = 0;
        while offset < size {
            crate::InterruptHandle::check_active()?;
            let length = (size - offset).min(buffer.len() as i64) as usize;
            if unsafe { read(self.file, buffer.as_mut_ptr().cast(), length as i32, offset) }
                != ffi::SQLITE_OK
            {
                return Err(Error::runtime("could not read the owned SQLite file"));
            }
            copy.write_all(&buffer[..length]).map_err(Error::external)?;
            offset += length as i64;
        }
        Ok(())
    }
}

impl Drop for ValidationLock<'_> {
    fn drop(&mut self) {
        // SAFETY: the borrowed connection owns the file and its VFS method table.
        unsafe {
            (self.unlock)(self.file, ffi::SQLITE_LOCK_NONE);
        }
    }
}

fn claim(connection: &Connection) -> mlua::Result<ValidationLock<'_>> {
    let mut file: *mut ffi::sqlite3_file = ptr::null_mut();
    // SAFETY: SQLite owns the main file and its method table for the lifetime
    // of the borrowed connection. The guard releases all acquired VFS locks.
    unsafe {
        let rc = ffi::sqlite3_file_control(
            connection.handle(),
            c"main".as_ptr(),
            ffi::SQLITE_FCNTL_FILE_POINTER,
            (&raw mut file).cast(),
        );
        if rc != ffi::SQLITE_OK || file.is_null() {
            return Err(Error::runtime("cannot identify SQLite journal file"));
        }
        let methods = &*(*file).pMethods;
        let lock = methods
            .xLock
            .ok_or_else(|| Error::runtime("SQLite file cannot be locked"))?;
        let unlock = methods
            .xUnlock
            .ok_or_else(|| Error::runtime("SQLite file cannot be unlocked"))?;
        if lock(file, ffi::SQLITE_LOCK_SHARED) != ffi::SQLITE_OK {
            return Err(Error::runtime("review journal is busy"));
        }
        let guard = ValidationLock {
            _connection: connection,
            file,
            unlock,
        };
        if lock(file, ffi::SQLITE_LOCK_EXCLUSIVE) != ffi::SQLITE_OK {
            return Err(Error::runtime("review journal is busy"));
        }
        Ok(guard)
    }
}

fn file_identity(path: &Path) -> mlua::Result<(u64, u64)> {
    let meta = fs::symlink_metadata(path).map_err(Error::external)?;
    if !meta.is_file() {
        return Err(Error::runtime("expected a regular SQLite journal"));
    }
    if meta.nlink() != 1 {
        return Err(Error::runtime(
            "review journal must have a single filesystem link",
        ));
    }
    Ok((meta.dev(), meta.ino()))
}

fn check_identity(connection: &Connection, expected: (u64, u64), path: &Path) -> mlua::Result<()> {
    let mut moved: std::ffi::c_int = 0;
    // SAFETY: HAS_MOVED writes one integer while the connection is live.
    let rc = unsafe {
        ffi::sqlite3_file_control(
            connection.handle(),
            c"main".as_ptr(),
            ffi::SQLITE_FCNTL_HAS_MOVED,
            (&raw mut moved).cast(),
        )
    };
    if rc != ffi::SQLITE_OK || moved != 0 || file_identity(path)? != expected {
        return Err(Error::runtime("review journal pathname changed"));
    }
    Ok(())
}

fn sidecars(path: &Path, creating: bool, destination: Option<&Path>) -> mlua::Result<()> {
    for suffix in ["-journal", "-wal", "-shm"] {
        let source = sidecar(path, suffix);
        let metadata = match fs::symlink_metadata(&source) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            result => result.map_err(Error::external)?,
        };
        if creating {
            return Err(Error::runtime("orphan SQLite sidecar at new journal path"));
        }
        if !metadata.is_file() || metadata.nlink() != 1 {
            return Err(Error::runtime("invalid review journal sidecar"));
        }
        if let Some(target) = destination
            && suffix != "-shm"
        {
            fs::copy(source, sidecar(target, suffix)).map_err(Error::external)?;
        }
    }
    Ok(())
}

fn open_connection(path: &Path) -> mlua::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_NOFOLLOW
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection =
        Connection::open_with_flags_and_vfs(path, flags, "unix-excl").map_err(Error::external)?;
    if connection
        .is_readonly(rusqlite::MAIN_DB)
        .map_err(Error::external)?
    {
        return Err(Error::runtime("review journal requires writable ownership"));
    }
    Ok(connection)
}

// Lock the private inode before publishing its name. Another process can see
// either no destination or a database that the starter already owns.
fn publish_claimed(path: &Path) -> mlua::Result<(Connection, (u64, u64))> {
    sidecars(path, true, None)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staged = tempfile::NamedTempFile::new_in(parent)
        .map_err(Error::external)?
        .into_temp_path();
    let owner = open_connection(&staged)?;
    let lock = claim(&owner)?;
    let identity = file_identity(&staged)?;
    staged
        .persist_noclobber(path)
        .map_err(|e| Error::external(e.error))?;
    drop(lock);
    Ok((owner, identity))
}

pub(super) fn with_owned(
    lua: &Lua,
    path: &Path,
    validate: Option<Function>,
    callback: Function,
) -> mlua::Result<MultiValue> {
    let name = path
        .file_name()
        .ok_or_else(|| Error::runtime("expected a database filename"))?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let path = parent.canonicalize().map_err(Error::external)?.join(name);
    let path = path.as_path();
    let (staged, identity) = if validate.is_none() {
        let (owner, id) = publish_claimed(path)?;
        (Some(owner), id)
    } else {
        (None, file_identity(path)?)
    };
    let connection = open_connection(path)?;
    let validation_lock = claim(&connection)?;
    drop(staged);
    check_identity(&connection, identity, path)?;
    if let Some(validate) = validate {
        let directory = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .map_err(Error::external)?;
        let copy = directory.path().join("receipt.db");
        validation_lock.copy_main(&copy)?;
        sidecars(path, false, Some(&copy))?;
        // Recovery happens only on the private copy until the caller accepts the receipt.
        let preview = Connection::open(&copy).map_err(Error::external)?;
        super::with_reader(lua, preview, validate)?;
        check_identity(&connection, identity, path)?;
    } else {
        sidecars(path, true, None)?;
    }
    drop(validation_lock);
    connection
        .pragma_update(None, "locking_mode", "EXCLUSIVE")
        .map_err(Error::external)?;
    // The mode retains a lock once acquired. Take it now so even a read-first
    // callback owns writes before it can invoke a second same-process opener.
    connection
        .execute_batch("BEGIN EXCLUSIVE; COMMIT")
        .map_err(Error::external)?;
    let mut database = super::Database::new(connection)?;
    let result = lua.scope(|scope| {
        callback.call::<MultiValue>(scope.create_userdata_ref_mut(&mut database)?)
    })?;
    check_identity(&database.connection, identity, path)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_first_owner_excludes_a_second_writer_in_the_same_lua_vm()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("review.db");
        Connection::open(&path)?.execute("CREATE TABLE review(id)", [])?;
        let lua = Lua::new();
        let ctx = lua.create_table()?;
        super::super::install(&lua, &ctx)?;
        lua.load(
            r#"
            local ctx, path = ...
            ctx.sqlite.with_owned_file(path, function() end, function(owner)
                owner:query("SELECT id FROM review")
                local wrote = false
                local ok = pcall(ctx.sqlite.with_open, path, function(other)
                    other:transaction(function(tx)
                        tx:execute("INSERT INTO review VALUES (2)")
                        wrote = true
                        error("roll back the competing writer")
                    end)
                end)
                assert(not ok and not wrote, "second writer entered while the owner was reading")
                owner:execute("INSERT INTO review VALUES (1)")
            end)
        "#,
        )
        .call::<()>((ctx, path.to_str()))?;
        assert_eq!(
            Connection::open(path)?
                .query_row("SELECT id FROM review", [], |r| r.get::<_, i64>(0))?,
            1
        );
        Ok(())
    }

    #[test]
    fn publication_stays_locked_until_the_final_connection_takes_ownership()
    -> Result<(), Box<dyn std::error::Error>> {
        const PROBE: &str = "FINO_SQLITE_PUBLICATION_PROBE";
        if let Some(path) = std::env::var_os(PROBE) {
            let path = Path::new(&path);
            assert!(
                claim(&open_connection(path)?).is_err(),
                "a concurrent resumer acquired the journal"
            );
            let ordinary = Connection::open(path)?;
            ordinary.busy_timeout(std::time::Duration::ZERO)?;
            let busy = ordinary.execute_batch("BEGIN IMMEDIATE").unwrap_err();
            assert_eq!(
                busy.sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseBusy)
            );
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        let path = dir.path().canonicalize()?.join("journal.db");
        let probe = || -> std::io::Result<()> {
            let child = std::process::Command::new(std::env::current_exe()?)
                .args(["--exact", "sqlite::owned::tests::publication_stays_locked_until_the_final_connection_takes_ownership"])
                .env(PROBE, &path).output()?;
            assert!(
                child.status.success(),
                "{}",
                String::from_utf8_lossy(&child.stdout)
            );
            assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"));
            Ok(())
        };
        let (staged, _) = publish_claimed(&path)?;
        probe()?;
        let owned = open_connection(&path)?;
        let lock = claim(&owned)?;
        drop(staged);
        probe()?;
        drop(lock);
        owned.execute_batch("CREATE TABLE review(id)")?;
        drop(owned);
        Connection::open(&path)?.execute("INSERT INTO review VALUES (1)", [])?;

        // Try a second owned opener and an ordinary SQLite writer from inside the
        // receipt validator, then check that closing both leaves external writers excluded.
        let host = Connection::open(&path)?;
        host.query_row("SELECT count(*) FROM review", [], |_| Ok(()))?;
        let lua = Lua::new();
        lua.scope(|scope| {
            let noop = lua.create_function(|_, _: mlua::Value| Ok(()))?;
            let validate = scope.create_function(|lua, _: mlua::Table| {
                let nested = lua.create_function(|_, _: mlua::Value| Ok(()))?;
                let failure = with_owned(lua, &path, Some(nested.clone()), nested).unwrap_err();
                assert!(failure.to_string().contains("busy"), "{failure}");
                let local = Connection::open(&path).map_err(Error::external)?;
                local
                    .busy_timeout(std::time::Duration::ZERO)
                    .map_err(Error::external)?;
                let busy = local.execute_batch("BEGIN IMMEDIATE").unwrap_err();
                assert_eq!(
                    busy.sqlite_error_code(),
                    Some(rusqlite::ErrorCode::DatabaseBusy)
                );
                drop(local);
                probe().map_err(Error::external)
            })?;
            with_owned(&lua, &path, Some(validate), noop)?;
            Ok(())
        })?;
        // The embedding host retained this ordinary connection across the owned
        // session. Closing that session must leave its subsequent lock effective.
        host.execute_batch("BEGIN IMMEDIATE")?;
        probe()?;
        host.execute_batch("ROLLBACK")?;
        Ok(())
    }
}
