//! Decode a TOML document into ordinary Luau values.
use ::toml::{
    Spanned,
    de::{DeTable, DeValue, ValueDeserializer},
};
use mlua::{Error, Lua, Table, Value};
use serde::Deserialize;

use crate::{InterruptHandle, json::MAX_SAFE_INTEGER};

const MAX_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let exports = lua.create_table()?;
    exports.raw_set("decode", lua.create_function(decode)?)?;
    exports.set_readonly(true);
    Ok(exports)
}

fn decode(lua: &Lua, value: Value) -> mlua::Result<Table> {
    InterruptHandle::check_active()?;
    let Value::String(text) = value else {
        return Err(Error::runtime("toml.decode expects a string"));
    };
    let bytes = text.as_bytes();
    if bytes.len() > MAX_BYTES {
        return Err(Error::runtime("toml.decode: document exceeds 16 MiB"));
    }
    let source = std::str::from_utf8(&bytes)
        .map_err(|_| Error::runtime("toml.decode: document must be valid UTF-8"))?;
    let parsed = DeTable::parse(source);
    InterruptHandle::check_active()?;
    let parsed = parsed
        .map_err(|error| source_error(source, error.span().map(|s| s.start), error.message()))?;
    decode_table(lua, source, parsed.get_ref())
}

fn source_error(source: &str, offset: Option<usize>, message: &str) -> Error {
    if let Some(prefix) = offset.and_then(|offset| source.get(..offset)) {
        let line = prefix.bytes().filter(|b| *b == b'\n').count() + 1;
        let column = prefix
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count()
            + 1;
        Error::runtime(format!(
            "toml.decode: line {line}, column {column}: {message}"
        ))
    } else {
        Error::runtime(format!("toml.decode: {message}"))
    }
}

fn decode_table(lua: &Lua, source: &str, items: &DeTable) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(0, items.len())?;
    for (key, item) in items {
        table.raw_set(key.get_ref().as_ref(), decode_value(lua, source, item)?)?;
    }
    Ok(table)
}

fn decode_value(lua: &Lua, source: &str, item: &Spanned<DeValue>) -> mlua::Result<Value> {
    InterruptHandle::check_active()?;
    let error = |message| source_error(source, Some(item.span().start), message);
    match item.get_ref() {
        DeValue::String(text) => lua.create_string(text.as_ref()).map(Value::String),
        DeValue::Boolean(value) => Ok(Value::Boolean(*value)),
        DeValue::Integer(value) => {
            let n = i64::from_str_radix(value.as_str(), value.radix())
                .ok()
                .filter(|n| (-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(n))
                .ok_or_else(|| error("integer exceeds the safe Luau range"))?;
            Ok(Value::Number(n as f64))
        }
        DeValue::Float(_) => f64::deserialize(ValueDeserializer::from(item.clone()))
            .map(Value::Number)
            .map_err(|_| error("float is out of range")),
        DeValue::Datetime(_) => lua.create_string(&source[item.span()]).map(Value::String),
        DeValue::Array(items) => {
            let table = lua.create_table_with_capacity(items.len(), 0)?;
            for (index, item) in items.iter().enumerate() {
                table.raw_set(index + 1, decode_value(lua, source, item)?)?;
            }
            Ok(Value::Table(table))
        }
        DeValue::Table(items) => decode_table(lua, source, items).map(Value::Table),
    }
}
