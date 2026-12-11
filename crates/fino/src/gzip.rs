//! Bounded gzip compression and multi-member decompression over Luau byte strings.
use std::io::{Read, Write};

use flate2::{Compression, bufread::GzDecoder, write::GzEncoder};
use mlua::{Error, Lua, LuaString, Table, Value};

use crate::InterruptHandle;

const MAX_RAW_BYTES: usize = 4 * 1024 * 1024;
const MAX_GZIP_BYTES: usize = 5 * 1024 * 1024;
const CHUNK: usize = 16 * 1024;

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let exports = lua.create_table()?;
    exports.raw_set("compress", lua.create_function(compress)?)?;
    exports.raw_set("decompress", lua.create_function(decompress)?)?;
    exports.set_readonly(true);
    Ok(exports)
}

fn compress(lua: &Lua, value: Value) -> mlua::Result<LuaString> {
    InterruptHandle::check_active()?;
    let Value::String(input) = value else {
        return Err(Error::runtime("gzip.compress expects a byte string"));
    };
    let bytes = input.as_bytes();
    if bytes.len() > MAX_RAW_BYTES {
        return Err(Error::runtime("gzip.compress: input exceeds 4 MiB"));
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    for chunk in bytes.chunks(CHUNK) {
        InterruptHandle::check_active()?;
        encoder.write_all(chunk)?;
    }
    let gzip = encoder.finish()?;
    InterruptHandle::check_active()?;
    if gzip.len() > MAX_GZIP_BYTES {
        return Err(Error::runtime("gzip.compress: output exceeds 5 MiB"));
    }
    lua.create_string(gzip)
}

fn decompress(lua: &Lua, value: Value) -> mlua::Result<LuaString> {
    InterruptHandle::check_active()?;
    let Value::String(input) = value else {
        return Err(Error::runtime("gzip.decompress expects a byte string"));
    };
    let bytes = input.as_bytes();
    if bytes.len() > MAX_GZIP_BYTES {
        return Err(Error::runtime("gzip.decompress: input exceeds 5 MiB"));
    }
    let mut decoder = GzDecoder::new(bytes.as_ref());
    let mut raw = Vec::new();
    let mut chunk = [0; CHUNK];
    loop {
        InterruptHandle::check_active()?;
        let n = decoder
            .read(&mut chunk)
            .map_err(|error| Error::runtime(format!("gzip.decompress: {error}")))?;
        if n == 0 {
            // A zero-length read marks a verified member trailer. The buffered
            // decoder leaves the next header, if any, in the input slice.
            let remaining = *decoder.get_ref();
            if remaining.is_empty() {
                break;
            }
            decoder.reset(remaining);
        } else {
            if n > MAX_RAW_BYTES - raw.len() {
                return Err(Error::runtime("gzip.decompress: output exceeds 4 MiB"));
            }
            raw.extend_from_slice(&chunk[..n]);
        }
    }
    InterruptHandle::check_active()?;
    lua.create_string(raw)
}
