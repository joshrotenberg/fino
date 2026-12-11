use std::io::{self, Read};

use mlua::{Error, Function, Lua, MaybeSend, Value};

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
            Value::Integer(n) if (0..=MAX_SAFE_INTEGER).contains(&n) => n as u64,
            Value::Number(n)
                if (0.0..=MAX_SAFE_INTEGER as f64).contains(&n) && n.fract() == 0.0 =>
            {
                n as u64
            }
            _ => return Err(invalid()),
        };
        InterruptHandle::check_active()?;
        let reader = open(&path).map_err(|e| path_error("fs.read_bounded", &path, e))?;
        let bytes = read_bytes(reader, &path, limit, MAX_STRING_BYTES)?;
        lua.create_string(bytes)
    })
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
        InterruptHandle::check_active()?;
        let remaining = limit - bytes.len();
        let requested = remaining.saturating_add(1).min(chunk.len());
        let read = reader.read(&mut chunk[..requested]);
        InterruptHandle::check_active()?;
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
