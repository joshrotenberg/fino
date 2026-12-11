//! Standard padded Base64 over binary-safe Luau strings.
use ::base64::{Engine, engine::general_purpose::STANDARD};
use mlua::{Error, Lua, Table, Value};

use crate::InterruptHandle;

// Each group of three bytes maps to four ASCII characters.
const MAX_RAW_BYTES: usize = 3 * 1024 * 1024;
const MAX_ENCODED_BYTES: usize = MAX_RAW_BYTES / 3 * 4;

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let module = lua.create_table()?;
    module.raw_set("encode", lua.create_function(encode)?)?;
    module.raw_set("decode", lua.create_function(decode)?)?;
    module.set_readonly(true);
    Ok(module)
}

fn encode(lua: &Lua, input: Value) -> mlua::Result<mlua::LuaString> {
    InterruptHandle::check_active()?;
    let Value::String(input) = input else {
        return Err(Error::runtime("base64.encode expects a byte string"));
    };
    let bytes = input.as_bytes();
    if bytes.len() > MAX_RAW_BYTES {
        return Err(Error::runtime("base64.encode: input exceeds 3 MiB"));
    }
    let encoded = STANDARD.encode(&*bytes);
    InterruptHandle::check_active()?;
    lua.create_string(encoded)
}

fn decode(lua: &Lua, input: Value) -> mlua::Result<mlua::LuaString> {
    InterruptHandle::check_active()?;
    let Value::String(input) = input else {
        return Err(Error::runtime("base64.decode expects a string"));
    };
    let text = input.as_bytes();
    if text.len() > MAX_ENCODED_BYTES {
        return Err(Error::runtime("base64.decode: input exceeds 4 MiB"));
    }
    let decoded = STANDARD.decode(&*text);
    InterruptHandle::check_active()?;
    let decoded = decoded.map_err(|error| Error::runtime(format!("base64.decode: {error}")))?;
    lua.create_string(decoded)
}
