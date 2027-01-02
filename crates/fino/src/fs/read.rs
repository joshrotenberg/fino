use std::{
    fs::File,
    io::{self, Read},
    mem::MaybeUninit,
};

use mlua::{Error, Function, Lua, LuaString, MaybeSend, Value, ffi};

use super::{path_error, path_string};
use crate::{InterruptHandle, json::MAX_SAFE_INTEGER};

// MAXSSIZE in the pinned Luau VM (VM/src/lstring.h).
const MAX_STRING_BYTES: usize = 1 << 30;

/// Build a `ctx.fs.read_bounded(path, max_bytes)` provider from an opener.
/// The opener supplies a reader positioned at the start, without first buffering
/// the source. The provider checks the byte limit while reading through EOF.
pub fn bounded_file_reader<R: Read>(
    lua: &Lua,
    open: impl Fn(&str) -> io::Result<R> + MaybeSend + 'static,
) -> mlua::Result<Function> {
    lua.create_function(move |lua, (path, limit): (Value, Value)| {
        let path = path_string(&path, "fs.read_bounded")?;
        let invalid =
            || Error::runtime("fs.read_bounded expects a non-negative safe integer byte limit");
        let limit = match limit {
            Value::Integer(n) if n >= 0 && n as u64 <= MAX_SAFE_INTEGER as u64 => n as u64,
            Value::Number(n)
                if (0.0..=MAX_SAFE_INTEGER as f64).contains(&n) && n.fract() == 0.0 =>
            {
                n as u64
            }
            _ => return Err(invalid()),
        };
        InterruptHandle::check_cleanup_active()?;
        let reader = open(&path).map_err(|e| path_error("fs.read_bounded", &path, e))?;
        let bytes = read_bytes(reader, &path, limit, MAX_STRING_BYTES)?;
        lua.create_string(bytes)
    })
}

// Files from this size are read into the string itself. Below it the copy costs
// too little to measure. It must stay above LUA_BUFFERSIZE, up to which
// `luaL_Strbuf` keeps the bytes in the struct.
const DIRECT_READ_BYTES: usize = 1024 * 1024;

/// Build the disk provider's `ctx.fs.read(path)`.
pub(super) fn whole_file_reader(lua: &Lua) -> mlua::Result<Function> {
    lua.create_function(|lua, value: Value| {
        let path = path_string(&value, "fs.read")?;
        crate::InterruptHandle::check_cleanup_active()?;
        let failure = |error| path_error("fs.read", &path, error);
        let mut file = File::open(path.as_ref()).map_err(failure)?;
        let size = file
            .metadata()
            .ok()
            .and_then(|metadata| usize::try_from(metadata.len()).ok())
            .unwrap_or(0);
        if (DIRECT_READ_BYTES..=MAX_STRING_BYTES).contains(&size) {
            return read_direct(lua, &mut file, size, failure);
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(failure)?;
        lua.create_string(bytes)
    })
}

/// Read `reader` to its end into a Luau string, expecting `size` bytes. Bytes of
/// that count are read into the string's storage, so they are not copied.
fn read_direct(
    lua: &Lua,
    mut reader: impl Read,
    size: usize,
    failure: impl Fn(io::Error) -> Error,
) -> mlua::Result<LuaString> {
    debug_assert!(size >= DIRECT_READ_BYTES);
    let mut result = Ok(0);
    let mut buffer = MaybeUninit::<ffi::luaL_Strbuf>::uninit();
    // SAFETY: exec_raw locks this VM and runs the closure in a protected call.
    // The closure owns nothing that needs dropping. The storage has room for at
    // least `size` bytes, `fill` never reports more, and the string stays on
    // the stack of that call while it is filled. For a size above
    // LUA_BUFFERSIZE the room is exact, and then Luau keeps the storage as the
    // string instead of copying it.
    let text: LuaString = unsafe {
        lua.exec_raw((), |state| {
            let buffer = buffer.as_mut_ptr();
            let storage = ffi::luaL_buffinitsize(state, buffer, size);
            result = fill(&mut reader, storage.cast(), size);
            ffi::luaL_pushresultsize(buffer, *result.as_ref().unwrap_or(&0));
        })
    }?;
    if result.map_err(&failure)? < size {
        return Ok(text);
    }
    // The file may have grown since its size was read.
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).map_err(failure)?;
    if rest.is_empty() {
        return Ok(text);
    }
    let mut bytes = text.as_bytes().to_vec();
    bytes.extend_from_slice(&rest);
    lua.create_string(bytes)
}

/// Read into `storage` until it is full or the input ends, and return the byte
/// count.
///
/// # Safety
///
/// `storage` must be valid for writes of `size` bytes and not be accessed
/// otherwise during the call. It may be uninitialized.
unsafe fn fill(reader: &mut impl Read, storage: *mut u8, size: usize) -> io::Result<usize> {
    // `Read` wants initialized bytes. Clearing one piece at a time, just before
    // it is read, keeps that in the processor's cache.
    const PIECE: usize = 256 * 1024;
    let (mut filled, mut cleared) = (0, 0);
    while filled < size {
        if filled == cleared {
            let length = PIECE.min(size - cleared);
            // SAFETY: the piece lies within the `size` bytes the caller vouches
            // for.
            unsafe { storage.add(cleared).write_bytes(0, length) };
            cleared += length;
        }
        // SAFETY: as above, and the bytes up to `cleared` are initialized.
        let piece =
            unsafe { std::slice::from_raw_parts_mut(storage.add(filled), cleared - filled) };
        match reader.read(piece) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

fn read_bytes(
    mut reader: impl Read,
    path: &str,
    requested_limit: u64,
    vm_limit: usize,
) -> mlua::Result<Vec<u8>> {
    let limit = requested_limit.min(vm_limit as u64) as usize;
    let mut bytes = Vec::new();
    let mut chunk = [0; 32 * 1024];
    loop {
        InterruptHandle::check_cleanup_active()?;
        let remaining = limit - bytes.len();
        let requested = remaining.saturating_add(1).min(chunk.len());
        let read = reader.read(&mut chunk[..requested]);
        InterruptHandle::check_cleanup_active()?;
        let count = match read {
            Ok(0) => break,
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(path_error("fs.read_bounded", path, e)),
        };
        if count > remaining {
            let reason = if requested_limit > vm_limit as u64 {
                format!("input exceeds Luau string limit of {vm_limit} bytes")
            } else {
                format!("input exceeds {limit} bytes")
            };
            return Err(Error::runtime(format!(
                "fs.read_bounded {path:?}: {reason}"
            )));
        }
        let needed = bytes.len() + count;
        if needed > bytes.capacity() {
            // Grow on demand, capping the output allocation even for short reads.
            let capacity = needed.max(bytes.capacity().saturating_mul(2)).min(limit);
            bytes
                .try_reserve_exact(capacity - bytes.len())
                .map_err(Error::external)?;
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Gives its pieces one at a time, then its error if it has one.
    struct Pieces(Vec<Vec<u8>>, Option<io::Error>);

    impl Read for Pieces {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() {
                return self.1.take().map_or(Ok(0), Err);
            }
            let piece = &mut self.0[0];
            let count = piece.len().min(buffer.len());
            buffer[..count].copy_from_slice(&piece[..count]);
            piece.drain(..count);
            if piece.is_empty() {
                self.0.remove(0);
            }
            Ok(count)
        }
    }

    #[test]
    fn a_direct_read_returns_the_file_as_it_is_at_the_end() -> mlua::Result<()> {
        let lua = Lua::new();
        let size = DIRECT_READ_BYTES + 3;
        let whole: Vec<u8> = (0..size).map(|index| (index % 251) as u8).collect();
        let grown = [&whole[..], b"more"].concat();
        let read = |pieces: Vec<Vec<u8>>, error| {
            read_direct(&lua, Pieces(pieces, error), size, |error| {
                Error::runtime(format!("failed: {error}"))
            })
        };
        // As long as expected, in one piece and in several.
        assert_eq!(read(vec![whole.clone()], None)?, whole);
        let (left, right) = whole.split_at(10);
        assert_eq!(read(vec![left.into(), right.into()], None)?, whole);
        // Cut off, emptied and extended after its size was read.
        assert_eq!(read(vec![left.into()], None)?, left);
        assert_eq!(read(vec![], None)?, b"");
        assert_eq!(read(vec![whole.clone(), b"more".into()], None)?, grown);
        // An error before the end and one after the expected size.
        for pieces in [vec![left.into()], vec![whole.clone()]] {
            let error = read(pieces, Some(io::Error::other("disk gone"))).unwrap_err();
            assert!(error.to_string().contains("failed: disk gone"), "{error}");
        }
        // The strings are ordinary, interned ones.
        lua.globals().set("a", read(vec![whole.clone()], None)?)?;
        lua.globals().set("b", lua.create_string(&whole)?)?;
        assert!(
            lua.load("return a == b and ({[a] = true})[b] and #a == #b")
                .eval::<bool>()?
        );
        Ok(())
    }

    #[test]
    fn enforces_the_vm_ceiling_even_if_the_caller_allows_more_bytes() -> mlua::Result<()> {
        // Exercise the actual capacity and read loop with a small VM ceiling.
        assert_eq!(read_bytes(&b"abc"[..], "file", 10, 3)?, b"abc");
        let mut source = Cursor::new(b"abcdef");
        let error = read_bytes(&mut source, "file", 10, 3).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("input exceeds Luau string limit of 3 bytes"),
            "{error}"
        );
        assert_eq!(source.position(), 4);
        Ok(())
    }
}
