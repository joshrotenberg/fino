use std::io::{self, Read};

use mlua::{Error, Function, Lua, MaybeSend, Value};

use super::{path_error, path_string};
use crate::{InterruptHandle, json::MAX_SAFE_INTEGER};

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
        let limit = usize::try_from(limit).map_err(|_| invalid())?;
        InterruptHandle::check_active()?;
        let mut reader = open(&path).map_err(|e| path_error("fs.read_bounded", &path, e))?;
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
                Err(e) => return Err(path_error("fs.read_bounded", &path, e)),
            };
            if count > remaining {
                return Err(Error::runtime(format!(
                    "fs.read_bounded {path:?}: input exceeds {limit} bytes"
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
        lua.create_string(bytes)
    })
}
