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
    let mut hash = Sha256::new();
    for chunk in bytes.chunks(CHUNK) {
        hash.update(chunk);
        InterruptHandle::check_active()?;
    }
    Ok(format!("{:x}", hash.finalize()))
}
