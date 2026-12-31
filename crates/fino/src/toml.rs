//! TOML over ordinary Luau values.
mod encode;
use ::toml::{
    Spanned,
    de::{DeTable, DeValue, ValueDeserializer},
};
use mlua::{Error, Lua, Table, Value};
use serde::Deserialize;
use toml_parser::parser::{Event, EventKind, RecursionGuard, parse_document};

use crate::{
    InterruptHandle,
    data_tables::{array_copy, array_marks},
    json::MAX_SAFE_INTEGER,
};

const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_VALUE_DEPTH: u32 = 64;
/// The parser's tree takes up to a kilobyte for each table or array.
const MAX_CONTAINERS: usize = 250_000;

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let exports = lua.create_table()?;
    let arrays = array_marks(lua, "fino::toml_arrays")?;
    let marks = arrays.clone();
    exports.raw_set(
        "decode",
        lua.create_function(move |lua, value| decode(lua, value, &marks))?,
    )?;
    let marks = arrays.clone();
    exports.raw_set(
        "array",
        lua.create_function(move |lua, value| array_copy(lua, value, &marks, "toml.array"))?,
    )?;
    exports.raw_set(
        "encode",
        lua.create_function(move |lua, value| encode::document(lua, value, &arrays))?,
    )?;
    exports.raw_set("datetime", lua.create_function(encode::datetime)?)?;
    exports.set_readonly(true);
    Ok(exports)
}

fn decode(lua: &Lua, value: Value, arrays: &Table) -> mlua::Result<Table> {
    InterruptHandle::check_active()?;
    let Value::String(text) = value else {
        return Err(Error::runtime("toml.decode expects a string"));
    };
    let bytes = text.as_bytes();
    if bytes.len() > MAX_BYTES {
        return Err(Error::runtime("toml.decode: document exceeds 4 MiB"));
    }
    let source = std::str::from_utf8(&bytes)
        .map_err(|_| Error::runtime("toml.decode: document must be valid UTF-8"))?;
    let size = check_size(source);
    InterruptHandle::check_active()?;
    size?;
    let parsed = DeTable::parse(source);
    InterruptHandle::check_active()?;
    let parsed = parsed
        .map_err(|error| source_error(source, error.span().map(|s| s.start), error.message()))?;
    decode_table(lua, arrays, source, parsed.get_ref())
}

// A dotted key can create several tables inside one inline table. Count their
// combined depth, and all tables and arrays, before the TOML parser allocates its
// recursively owned tree. A table counts each time a header or a dotted key
// names it.
fn check_size(source: &str) -> mlua::Result<()> {
    let tokens = toml_parser::Source::new(source).lex().into_vec();
    let mut parents = Vec::new();
    let mut key_parts = 0;
    let mut containers = 0;
    let mut too_deep = None;
    let mut too_many = None;
    let mut visit = |event: Event| {
        let parent = parents.last().copied().unwrap_or(0);
        let depth = match event.kind() {
            EventKind::SimpleKey => {
                key_parts += 1;
                containers += usize::from(key_parts > 1);
                parent + key_parts
            }
            EventKind::Scalar | EventKind::ArrayOpen | EventKind::InlineTableOpen => {
                let depth = parent + key_parts.max(1);
                if event.kind() != EventKind::Scalar {
                    containers += 1;
                    parents.push(depth);
                }
                key_parts = 0;
                depth
            }
            EventKind::ArrayClose | EventKind::InlineTableClose => {
                parents.pop();
                return;
            }
            EventKind::StdTableClose | EventKind::ArrayTableClose => {
                key_parts = 0;
                containers += 1;
                0
            }
            _ => return,
        };
        if depth > MAX_VALUE_DEPTH {
            too_deep.get_or_insert(event.span().start());
        }
        if containers > MAX_CONTAINERS {
            too_many.get_or_insert(event.span().start());
        }
    };
    let mut error = None;
    parse_document(
        &tokens,
        &mut RecursionGuard::new(&mut visit, MAX_VALUE_DEPTH),
        &mut error,
    );
    if let Some(error) = error {
        let mut message = error.description().to_owned();
        if let Some(expected) = error.expected() {
            let tokens = expected
                .iter()
                .map(|token| match token {
                    toml_parser::Expected::Literal(text) => format!("{text:?}"),
                    toml_parser::Expected::Description(text) => text.to_string(),
                    _ => String::from("another token"),
                })
                .collect::<Vec<_>>();
            message.push_str(", expected ");
            if tokens.is_empty() {
                message.push_str("nothing");
            } else {
                message.push_str(&tokens.join(" or "));
            }
        }
        return Err(source_error(
            source,
            error.unexpected().map(|span| span.start()),
            &message,
        ));
    }
    if let Some(offset) = too_deep {
        return Err(source_error(
            source,
            Some(offset),
            "value nesting exceeds 64 levels",
        ));
    }
    if let Some(offset) = too_many {
        return Err(source_error(
            source,
            Some(offset),
            "document has more than 250000 tables and arrays",
        ));
    }
    Ok(())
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

fn decode_table(lua: &Lua, arrays: &Table, source: &str, items: &DeTable) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(0, items.len())?;
    for (key, item) in items {
        table.raw_set(
            key.get_ref().as_ref(),
            decode_value(lua, arrays, source, item)?,
        )?;
    }
    Ok(table)
}

fn decode_value(
    lua: &Lua,
    arrays: &Table,
    source: &str,
    item: &Spanned<DeValue>,
) -> mlua::Result<Value> {
    InterruptHandle::check_active()?;
    let error = |message| source_error(source, Some(item.span().start), message);
    match item.get_ref() {
        DeValue::String(text) => lua.create_string(text.as_ref()).map(Value::String),
        DeValue::Boolean(value) => Ok(Value::Boolean(*value)),
        DeValue::Integer(value) => {
            // The parser leaves missing and invalid digits to its caller.
            use std::num::IntErrorKind::{NegOverflow, PosOverflow};
            match i64::from_str_radix(value.as_str(), value.radix()) {
                Ok(n) if (-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(&n) => {
                    Ok(Value::Number(n as f64))
                }
                Err(why) if !matches!(why.kind(), PosOverflow | NegOverflow) => {
                    Err(error("invalid integer"))
                }
                _ => Err(error("integer exceeds the safe Luau range")),
            }
        }
        DeValue::Float(_) => f64::deserialize(ValueDeserializer::from(item.clone()))
            .map(Value::Number)
            .map_err(|_| error("float is out of range")),
        DeValue::Datetime(_) => lua.create_string(&source[item.span()]).map(Value::String),
        DeValue::Array(items) => {
            let table = lua.create_table_with_capacity(items.len(), 0)?;
            for (index, item) in items.iter().enumerate() {
                table.raw_set(index + 1, decode_value(lua, arrays, source, item)?)?;
            }
            arrays.raw_set(&table, true)?;
            Ok(Value::Table(table))
        }
        DeValue::Table(items) => decode_table(lua, arrays, source, items).map(Value::Table),
    }
}
