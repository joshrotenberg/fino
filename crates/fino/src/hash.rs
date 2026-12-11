//! SHA-256 checksums over binary-safe Luau strings.
use mlua::{Error, Lua, Table, Value};
use sha2::{Digest, Sha256};

use crate::InterruptHandle;

const MAX_BYTES: usize = 16 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let exports = lua.create_table()?;
    exports.raw_set("sha256", lua.create_function(sha256)?)?;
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

fn digest_chunks<'a>(chunks: impl Iterator<Item = &'a [u8]>) -> mlua::Result<String> {
    let mut hash = Sha256::new();
    for chunk in chunks {
        hash.update(chunk);
        InterruptHandle::check_active()?;
    }
    Ok(format!("{:x}", hash.finalize()))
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
}
