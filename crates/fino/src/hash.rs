//! SHA-256 checksums over binary-safe Luau strings and, with `files`, files.
use std::sync::{Arc, Mutex, PoisonError};
#[cfg(feature = "files")]
use std::{
    io::{self, Read},
    path::Path,
};

use mlua::{Error, Lua, MultiValue, ObjectLike, Table, Value};
use sha2::{Digest, Sha256};

use crate::{InterruptHandle, scoped_call};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let exports = lua.create_table()?;
    exports.raw_set("sha256", lua.create_function(sha256)?)?;
    exports.raw_set(
        "sha256_file",
        scoped_call::function(lua, module_sha256_file)?,
    )?;
    exports.raw_set("sha256_hasher", lua.create_function(sha256_hasher)?)?;
    exports.set_readonly(true);
    Ok(exports)
}

fn sha256(_: &Lua, value: Value) -> mlua::Result<String> {
    InterruptHandle::check_active()?;
    let Value::String(input) = value else {
        return Err(Error::runtime("hash.sha256 expects a byte string"));
    };
    let bytes = input.as_bytes();
    if bytes.len() > MAX_BYTES {
        return Err(Error::runtime("hash.sha256: input exceeds 16 MiB"));
    }
    digest_chunks(bytes.chunks(CHUNK))
}

/// `hash.sha256_file(ctx, path)`, which hands the path to `ctx.fs.sha256_file`.
/// The messages about the context are those of `@fino/context-check`. A value
/// that the provider raises and that is not a string reaches the caller as it
/// was raised.
fn module_sha256_file(lua: &Lua, (context, path): (Value, Value)) -> mlua::Result<MultiValue> {
    InterruptHandle::check_active()?;
    let failure = |problem: &str| Error::runtime(format!("hash.sha256_file: {problem}"));
    let not_context = |found: &str| {
        failure(&format!(
            "the first argument must be the script context (ctx), got {found}"
        ))
    };
    let fs: Value = match &context {
        Value::Table(table) => table.get("fs")?,
        Value::UserData(data) => data.get("fs")?,
        Value::Integer(_) => return Err(not_context("number")),
        other => return Err(not_context(other.type_name())),
    };
    if fs.is_nil() {
        if let Value::Table(table) = &context
            && !table.raw_get::<Value>("resource_owner")?.is_nil()
        {
            return Err(not_context("a task scope"));
        }
        return Err(failure(
            "the first argument has no 'fs'. Pass the script context (ctx). If you did, this host does not provide 'fs'.",
        ));
    }
    let digest: Value = match &fs {
        Value::Table(table) => table.get("sha256_file")?,
        Value::UserData(data) => data.get("sha256_file")?,
        _ => Value::Nil,
    };
    let Value::Function(digest) = digest else {
        return Err(failure("host does not provide fs.sha256_file"));
    };
    let results = scoped_call::call::<MultiValue>(lua, &digest, path)?;
    match (results.len(), results.front()) {
        (1, Some(Value::String(_))) => Ok(results),
        _ => Err(failure("fs.sha256_file must return a string")),
    }
}

fn digest_chunks<'a>(chunks: impl Iterator<Item = &'a [u8]>) -> mlua::Result<String> {
    let mut hash = Sha256::new();
    update_chunks(&mut hash, chunks)?;
    Ok(hex(hash))
}

fn update_chunks<'a>(
    hash: &mut Sha256,
    chunks: impl Iterator<Item = &'a [u8]>,
) -> mlua::Result<()> {
    for chunk in chunks {
        hash.update(chunk);
        InterruptHandle::check_active()?;
    }
    Ok(())
}

fn hex(hash: Sha256) -> String {
    format!("{:x}", hash.finalize())
}

/// A hasher that takes its data in pieces. It holds the state of SHA-256 and
/// none of the data. `finish` takes the state, and so does an interrupted
/// `update`, which leaves the digest of only a part.
fn sha256_hasher(lua: &Lua, _: ()) -> mlua::Result<Table> {
    InterruptHandle::check_active()?;
    let state = Arc::new(Mutex::new(Some(Sha256::new())));
    let hasher = lua.create_table()?;
    let updated = Arc::clone(&state);
    hasher.raw_set(
        "update",
        lua.create_function(move |_, value: Value| {
            InterruptHandle::check_active()?;
            let mut state = updated.lock().unwrap_or_else(PoisonError::into_inner);
            let mut hash = state.take().ok_or_else(|| finished("hasher.update"))?;
            let Value::String(input) = value else {
                *state = Some(hash);
                return Err(Error::runtime("hasher.update expects a byte string"));
            };
            update_chunks(&mut hash, input.as_bytes().chunks(CHUNK))?;
            *state = Some(hash);
            Ok(())
        })?,
    )?;
    hasher.raw_set(
        "finish",
        lua.create_function(move |_, ()| {
            InterruptHandle::check_active()?;
            let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
            state
                .take()
                .map(hex)
                .ok_or_else(|| finished("hasher.finish"))
        })?,
    )?;
    hasher.set_readonly(true);
    Ok(hasher)
}

fn finished(operation: &str) -> Error {
    Error::runtime(format!("{operation}: the hasher has already finished"))
}

/// The disk provider's `ctx.fs.sha256_file(path)`.
#[cfg(feature = "files")]
pub(crate) fn sha256_file(_: &Lua, path: Value) -> mlua::Result<String> {
    let path = crate::paths::path_string(&path, "hash.sha256_file")?;
    let path: &str = path.as_ref();
    InterruptHandle::check_active()?;
    let failure = |error: io::Error| Error::runtime(format!("hash.sha256_file {path:?}: {error}"));
    // Opening a directory works on some systems and fails on others, each with
    // its own message.
    if Path::new(path).is_dir() {
        return Err(failure(io::ErrorKind::IsADirectory.into()));
    }
    // A pipe without a writer must not block before the interrupt check, and a
    // device can have no end.
    let (file, _) = crate::fs::write::open_copy_source(Path::new(path), true).map_err(|error| {
        match error.get_ref() {
            Some(_) => failure(io::Error::other("expected a regular file")),
            None => failure(error),
        }
    })?;
    digest_reader(file, failure)
}

/// Hash `reader` to its end through one buffer of `CHUNK` bytes.
#[cfg(feature = "files")]
fn digest_reader(
    mut reader: impl Read,
    failure: impl Fn(io::Error) -> Error,
) -> mlua::Result<String> {
    let mut hash = Sha256::new();
    let mut chunk = vec![0; CHUNK];
    loop {
        InterruptHandle::check_active()?;
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => hash.update(&chunk[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(failure(error)),
        }
    }
    InterruptHandle::check_active()?;
    Ok(hex(hash))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Interrupted;

    #[test]
    fn stops_hashing_before_reading_the_next_chunk_after_interruption() {
        let handle = InterruptHandle::default();
        let bytes = vec![0; CHUNK * 3];
        let mut visited = 0;
        let operation = handle.run(|| {
            let chunks = bytes.chunks(CHUNK).inspect(|_| {
                visited += 1;
                if visited == 2 {
                    assert!(handle.request());
                }
            });
            let error = digest_chunks(chunks).unwrap_err();
            assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
            assert_eq!(visited, 2);
            Ok(())
        });
        assert!(
            operation
                .unwrap_err()
                .downcast_ref::<Interrupted>()
                .is_some()
        );
    }

    /// Gives `left` bytes of zeros, and reports each call.
    #[cfg(feature = "files")]
    struct Zeros<F: FnMut(&[u8]) -> io::Result<()>> {
        left: usize,
        call: F,
    }

    #[cfg(feature = "files")]
    impl<F: FnMut(&[u8]) -> io::Result<()>> Read for Zeros<F> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            (self.call)(buffer)?;
            let count = buffer.len().min(self.left);
            buffer[..count].fill(0);
            self.left -= count;
            Ok(count)
        }
    }

    #[cfg(feature = "files")]
    fn failed(error: io::Error) -> Error {
        Error::runtime(format!("failed: {error}"))
    }

    #[cfg(feature = "files")]
    #[test]
    fn a_file_is_read_through_one_chunk_and_an_interrupted_read_is_retried() -> mlua::Result<()> {
        let size = 64 * 1024 * 1024 + 5;
        let mut buffers = std::collections::HashSet::new();
        let mut calls = 0;
        let digest = digest_reader(
            Zeros {
                left: size,
                call: |buffer: &[u8]| {
                    assert_eq!(buffer.len(), CHUNK);
                    buffers.insert(buffer.as_ptr());
                    calls += 1;
                    match calls {
                        1 | 3 => Err(io::ErrorKind::Interrupted.into()),
                        _ => Ok(()),
                    }
                },
            },
            failed,
        )?;
        assert_eq!(digest, digest_chunks([&vec![0; size][..]].into_iter())?);
        assert_eq!(buffers.len(), 1);

        let refused = Zeros {
            left: size,
            call: |_: &[u8]| Err(io::Error::other("disk gone")),
        };
        let error = digest_reader(refused, failed).unwrap_err();
        assert!(error.to_string().contains("failed: disk gone"), "{error}");
        Ok(())
    }

    #[cfg(feature = "files")]
    #[test]
    fn stops_reading_a_file_after_interruption() {
        let handle = InterruptHandle::default();
        let mut calls = 0;
        let operation = handle.run(|| {
            let reader = Zeros {
                left: CHUNK * 3,
                call: |_: &[u8]| {
                    calls += 1;
                    if calls == 2 {
                        assert!(handle.request());
                    }
                    Ok(())
                },
            };
            let error = digest_reader(reader, failed).unwrap_err();
            assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
            Ok(())
        });
        assert!(operation.is_err());
        assert_eq!(calls, 2);
    }
}
