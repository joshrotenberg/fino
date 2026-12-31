//! POSIX single-owner journal sessions. One SQLite VFS lock protects the inode
//! from publication or validation until the SQL connection has finished closing.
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

// Use the ordinary POSIX VFS so an idle connection in an embedding host can
// outlive this owner without extending its operating-system lock.
struct FileLock {
    _connection: Connection,
    identity: (u64, u64),
    file: *mut ffi::sqlite3_file,
}

impl FileLock {
    // SQLite still manages both descriptors with the ordinary POSIX VFS,
    // including deferred closes for any other connections to the same inode.
    // The SQL pager can change its logical lock level without releasing the
    // owner's physical lock. Hot-journal recovery has no competing reservation.
    fn with_database<T>(
        &self,
        path: &Path,
        callback: impl FnOnce(&mut super::Database) -> mlua::Result<T>,
    ) -> mlua::Result<T> {
        let connection = open_connection(path)?;
        check_identity(&connection, self.identity, path)?;
        let file = main_file(&connection)?;
        // SAFETY: this private connection has not run SQL. Its main file uses
        // the unix VFS; every method except locking retains its original ABI.
        let methods = unsafe {
            ffi::sqlite3_io_methods {
                xLock: Some(lock_held),
                xUnlock: Some(lock_held),
                xCheckReservedLock: Some(no_other_writer),
                ..*(*file).pMethods
            }
        };
        // Move the connection into the scope of its method table. On success,
        // error or unwind SQLite closes while the table and owner remain live.
        let mut database = {
            let pager = connection;
            unsafe { (*file).pMethods = &methods };
            // Exclusive pager mode permits WAL recovery without shared memory.
            pager
                .pragma_update(None, "locking_mode", "EXCLUSIVE")
                .map_err(Error::external)?;
            let mut database = super::Database::new(pager)?;
            database.fixed_journal = true;
            database
        };
        let result = callback(&mut database)?;
        check_identity(&database.connection, self.identity, path)?;
        Ok(result)
    }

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

fn main_file(connection: &Connection) -> mlua::Result<*mut ffi::sqlite3_file> {
    let mut file: *mut ffi::sqlite3_file = ptr::null_mut();
    // SAFETY: SQLite supplies the main file and owns it until the connection closes.
    let rc = unsafe {
        ffi::sqlite3_file_control(
            connection.handle(),
            c"main".as_ptr(),
            ffi::SQLITE_FCNTL_FILE_POINTER,
            (&raw mut file).cast(),
        )
    };
    if rc != ffi::SQLITE_OK || file.is_null() {
        return Err(Error::runtime("cannot identify SQLite journal file"));
    }
    Ok(file)
}

fn claim(path: &Path) -> mlua::Result<FileLock> {
    let identity = file_identity(path)?;
    let connection = open_connection(path)?;
    let file = main_file(&connection)?;
    // SAFETY: the VFS normally releases these locks in xClose, on both success
    // and failure. No SQL runs on this connection or changes its lock level.
    unsafe {
        let methods = &*(*file).pMethods;
        let lock = methods
            .xLock
            .ok_or_else(|| Error::runtime("SQLite file cannot be locked"))?;
        if lock(file, ffi::SQLITE_LOCK_SHARED) != ffi::SQLITE_OK
            || lock(file, ffi::SQLITE_LOCK_EXCLUSIVE) != ffi::SQLITE_OK
        {
            return Err(Error::runtime("review journal is busy"));
        }
    }
    check_identity(&connection, identity, path)?;
    Ok(FileLock {
        _connection: connection,
        identity,
        file,
    })
}

unsafe extern "C" fn lock_held(_: *mut ffi::sqlite3_file, _: i32) -> i32 {
    ffi::SQLITE_OK
}

unsafe extern "C" fn no_other_writer(_: *mut ffi::sqlite3_file, reserved: *mut i32) -> i32 {
    // SAFETY: xCheckReservedLock's output is a writable SQLite integer.
    unsafe { reserved.write(0) };
    ffi::SQLITE_OK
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
        Connection::open_with_flags_and_vfs(path, flags, "unix").map_err(Error::external)?;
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
fn publish_claimed(path: &Path) -> mlua::Result<FileLock> {
    sidecars(path, true, None)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staged = tempfile::NamedTempFile::new_in(parent)
        .map_err(Error::external)?
        .into_temp_path();
    let owner = claim(&staged)?;
    staged
        .persist_noclobber(path)
        .map_err(|e| Error::external(e.error))?;
    Ok(owner)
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
    let owner = if validate.is_none() {
        publish_claimed(path)?
    } else {
        claim(path)?
    };
    if let Some(validate) = validate {
        let directory = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .map_err(Error::external)?;
        let copy = directory.path().join("receipt.db");
        owner.copy_main(&copy)?;
        sidecars(path, false, Some(&copy))?;
        // Recovery happens only on the private copy until the caller accepts the receipt.
        let preview = Connection::open(&copy).map_err(Error::external)?;
        super::with_reader(lua, preview, Default::default(), validate)?;
    } else {
        sidecars(path, true, None)?;
    }
    owner.with_database(path, |database| {
        lua.scope(|scope| {
            crate::scoped_call::call::<MultiValue>(
                lua,
                &callback,
                scope.create_userdata_ref_mut(database)?,
            )
        })
    })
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
    fn scoped_ownership_excludes_writers_from_publication_through_callback()
    -> Result<(), Box<dyn std::error::Error>> {
        const PROBE: &str = "FINO_SQLITE_PUBLICATION_PROBE";
        if let Some(path) = std::env::var_os(PROBE) {
            let path = Path::new(&path);
            if std::env::var_os("FINO_SQLITE_EXPECT_RELEASED").is_some() {
                let writer = Connection::open(path)?;
                writer.busy_timeout(std::time::Duration::ZERO)?;
                writer.execute_batch("BEGIN IMMEDIATE; INSERT INTO review VALUES (3); COMMIT")?;
                return Ok(());
            }
            assert!(
                claim(path).is_err(),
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
        let probe = |released: bool| -> std::io::Result<()> {
            let mut command = std::process::Command::new(std::env::current_exe()?);
            if released {
                command.env("FINO_SQLITE_EXPECT_RELEASED", "1");
            }
            let child = command
                .args(["--exact", "sqlite::owned::tests::scoped_ownership_excludes_writers_from_publication_through_callback"])
                .env(PROBE, &path).output()?;
            assert!(
                child.status.success(),
                "{}{}",
                String::from_utf8_lossy(&child.stdout),
                String::from_utf8_lossy(&child.stderr)
            );
            assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"));
            Ok(())
        };
        let owner = publish_claimed(&path)?;
        probe(false)?;
        owner.with_database(&path, |db| {
            db.connection
                .execute_batch("CREATE TABLE review(id)")
                .map_err(Error::external)?;
            probe(false).map_err(Error::external)
        })?;
        probe(false)?;
        drop(owner);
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
                probe(false).map_err(Error::external)
            })?;
            with_owned(&lua, &path, Some(validate), noop)?;
            Ok(())
        })?;
        // The embedding host retained this ordinary connection across the owned
        // session. Closing that session must leave its subsequent lock effective.
        probe(true)?;
        let fail =
            lua.create_function(|_, _: mlua::Value| Err::<(), _>(Error::runtime("declined")))?;
        let noop = lua.create_function(|_, _: mlua::Value| Ok(()))?;
        for (validate, callback) in [(fail.clone(), noop.clone()), (noop, fail)] {
            let error = with_owned(&lua, &path, Some(validate), callback).unwrap_err();
            assert!(error.to_string().contains("declined"), "{error}");
            probe(true)?;
        }
        host.execute_batch("BEGIN IMMEDIATE")?;
        probe(false)?;
        host.execute_batch("ROLLBACK")?;
        probe(true)?;
        Ok(())
    }
}
