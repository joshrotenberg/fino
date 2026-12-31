//! Header-neutral CSV over dense Luau arrays and byte strings.
use std::io::Read;

use ::csv::{ByteRecord, QuoteStyle, ReaderBuilder, Terminator, WriterBuilder};
use mlua::{Error, Lua, LuaString, Table, Value};

use crate::InterruptHandle;

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let exports = lua.create_table()?;
    exports.raw_set("encode", lua.create_function(encode)?)?;
    exports.raw_set("decode", lua.create_function(decode)?)?;
    exports.set_readonly(true);
    Ok(exports)
}

fn array(value: Value, label: &str) -> mlua::Result<(Table, usize)> {
    let invalid = || Error::runtime(format!("csv.encode: {label} must be a dense array"));
    let Value::Table(table) = value else {
        return Err(invalid());
    };
    let mut count = 0;
    let mut last = 0;
    table.for_each::<Value, Value>(|key, _| {
        InterruptHandle::check_active()?;
        let Value::Integer(index) = key else {
            return Err(invalid());
        };
        let index = usize::try_from(index)
            .ok()
            .filter(|&index| index > 0)
            .ok_or_else(invalid)?;
        count += 1;
        last = last.max(index);
        Ok(())
    })?;
    if last != count {
        return Err(invalid());
    }
    Ok((table, count))
}

fn encode(lua: &Lua, value: Value) -> mlua::Result<LuaString> {
    InterruptHandle::check_active()?;
    let failure = |error| Error::runtime(format!("csv.encode: {error}"));
    let (rows, len) = array(value, "rows")?;
    let mut writer = WriterBuilder::new()
        .flexible(true)
        .terminator(Terminator::CRLF)
        .quote_style(QuoteStyle::Always)
        .from_writer(Vec::new());
    let mut record = ByteRecord::new();
    for row in 1..=len {
        InterruptHandle::check_active()?;
        let (fields, count) = array(rows.raw_get(row)?, &format!("row {row}"))?;
        if count == 0 {
            return Err(Error::runtime(format!(
                "csv.encode: row {row} has no fields"
            )));
        }
        record.clear();
        for column in 1..=count {
            InterruptHandle::check_active()?;
            let Value::String(field) = fields.raw_get(column)? else {
                return Err(Error::runtime(format!(
                    "csv.encode: row {row} field {column} must be a string"
                )));
            };
            record.push_field(field.as_bytes().as_ref());
        }
        writer.write_byte_record(&record).map_err(failure)?;
    }
    let bytes = writer
        .into_inner()
        .map_err(|error| Error::runtime(format!("csv.encode: {error}")))?;
    lua.create_string(bytes)
}

/// A last row that is read after the text. An open quote takes it into its field.
const SENTINEL: &[u8] = b"\nX";

fn line_breaks(text: &[u8]) -> usize {
    let next = text.iter().skip(1).map(Some).chain([None]);
    text.iter()
        .zip(next)
        .filter(|&(&byte, next)| byte == b'\n' || byte == b'\r' && next != Some(&b'\n'))
        .count()
}

fn decode(lua: &Lua, value: Value) -> mlua::Result<Table> {
    InterruptHandle::check_active()?;
    let Value::String(text) = value else {
        return Err(Error::runtime("csv.decode expects a string"));
    };
    let bytes = text.as_bytes();
    let mut reader = ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(bytes.as_ref().chain(SENTINEL));
    let end = (bytes.len() + SENTINEL.len()) as u64;
    let rows = lua.create_table()?;
    let mut record = ByteRecord::new();
    let mut index = 1;
    loop {
        InterruptHandle::check_active()?;
        let has_row = reader
            .read_byte_record(&mut record)
            .map_err(|error| Error::runtime(format!("csv.decode: {error}")))?;
        InterruptHandle::check_active()?;
        if !has_row {
            break;
        }
        if reader.position().byte() == end {
            let last = &record[record.len() - 1];
            let Some(open) = last.strip_suffix(SENTINEL) else {
                break;
            };
            return Err(Error::runtime(format!(
                "csv.decode: the quote that opens row {index} field {} on line {} is never closed",
                record.len(),
                1 + line_breaks(&bytes) - line_breaks(open),
            )));
        }
        let row = lua.create_table_with_capacity(record.len(), 0)?;
        for (column, field) in record.iter().enumerate() {
            InterruptHandle::check_active()?;
            row.raw_set(column + 1, lua.create_string(field)?)?;
        }
        rows.raw_set(index, row)?;
        index += 1;
    }
    Ok(rows)
}
