//! POSIX single-owner journal sessions. The SQLite connection that owns the
//! native lock also runs every transaction after receipt validation.
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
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

// unix-excl takes its process-wide exclusive lock at the first VFS lock request
// and retains it until close. Prime it before SQL can recover a hot journal.
fn claim(connection: &Connection) -> mlua::Result<()> {
    let mut file: *mut ffi::sqlite3_file = ptr::null_mut();
    // SAFETY: this connection is exclusively borrowed by this thread. SQLite owns
    // the main file and its method table until the connection closes. Pair the
    // VFS lock/unlock so the pager starts with its normal logical lock state.
    let result = unsafe {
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
        let rc = lock(file, ffi::SQLITE_LOCK_SHARED);
        if rc == ffi::SQLITE_OK {
            unlock(file, ffi::SQLITE_LOCK_NONE)
        } else {
            rc
        }
    };
    if result != ffi::SQLITE_OK {
        return Err(Error::runtime("review journal is busy"));
    }
    Ok(())
}

fn check_identity(connection: &Connection, file: &File, path: &Path) -> mlua::Result<()> {
    let open = file.metadata().map_err(Error::external)?;
    let named = fs::symlink_metadata(path).map_err(Error::external)?;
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
    if rc != ffi::SQLITE_OK
        || moved != 0
        || !named.is_file()
        || (open.dev(), open.ino()) != (named.dev(), named.ino())
    {
        return Err(Error::runtime("review journal pathname changed"));
    }
    if open.nlink() != 1 {
        return Err(Error::runtime(
            "review journal must have a single filesystem link",
        ));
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

pub(super) fn with_owned(
    lua: &Lua,
    path: &Path,
    validate: Option<Function>,
    callback: Function,
) -> mlua::Result<MultiValue> {
    let creating = validate.is_none();
    if creating {
        sidecars(path, true, None)?;
    }
    if !creating {
        let meta = fs::symlink_metadata(path).map_err(Error::external)?;
        if !meta.is_file() {
            return Err(Error::runtime("expected a regular SQLite journal"));
        }
        if meta.nlink() != 1 {
            return Err(Error::runtime(
                "review journal must have a single filesystem link",
            ));
        }
    }
    // Retain this descriptor through SQLite close: closing any fd for this inode
    // mid-session would release process-associated POSIX record locks.
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(creating)
        .mode(0o600)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)
        .map_err(Error::external)?;
    if !file.metadata().map_err(Error::external)?.is_file() {
        return Err(Error::runtime("expected a regular SQLite journal"));
    }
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
    claim(&connection)?;
    check_identity(&connection, &file, path)?;
    if let Some(validate) = validate {
        let directory = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .map_err(Error::external)?;
        let copy = directory.path().join("receipt.db");
        io::copy(
            &mut file,
            &mut File::create(&copy).map_err(Error::external)?,
        )
        .map_err(Error::external)?;
        sidecars(path, false, Some(&copy))?;
        // Recovery happens only on the private copy until the caller accepts the receipt.
        let preview = Connection::open(&copy).map_err(Error::external)?;
        super::with_reader(lua, preview, validate)?;
        check_identity(&connection, &file, path)?;
    } else {
        sidecars(path, true, None)?;
    }
    connection
        .pragma_update(None, "locking_mode", "EXCLUSIVE")
        .map_err(Error::external)?;
    let mut database = super::Database::new(connection)?;
    let result = lua.scope(|scope| {
        callback.call::<MultiValue>(scope.create_userdata_ref_mut(&mut database)?)
    })?;
    check_identity(&database.connection, &file, path)?;
    Ok(result)
}
