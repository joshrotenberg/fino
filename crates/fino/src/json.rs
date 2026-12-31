//! JSON over ordinary Luau values, with private weak markers for empty arrays.
//!
//! Documents normally take the direct paths in `decode` and `encode`, which
//! work on the raw Luau stack. Those decline anything they do not fully
//! accept. The serde_json reference path below then produces the result or,
//! far more often, the error message.
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashSet,
    ffi::c_void,
    io,
};

use mlua::{Error, Lua, Table, Value};
use serde::{
    Serialize, Serializer,
    ser::{Error as _, SerializeMap, SerializeSeq},
};
use serde_json::Value as Json;

use crate::{
    InterruptHandle,
    data_tables::{Shape, array_values, shape},
};

mod decode;
mod encode;
mod marks;
#[cfg(test)]
mod tests;

pub(crate) const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_DEPTH: usize = 127;
pub(crate) const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;
const TOO_LARGE: &str = "encoded document exceeds 16 MiB";
const UNSAFE_INTEGER: &str = "integer exceeds the safe Luau range";

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let arrays = marks::holder(lua)?;
    let exports = lua.create_table()?;
    exports.raw_set("null", Value::NULL)?;
    let marks = arrays.clone();
    exports.raw_set(
        "encode",
        lua.create_function(move |lua, value: Value| {
            lua.create_string(encode(lua, &marks, value)?)
        })?,
    )?;
    let marks = arrays.clone();
    exports.raw_set(
        "is_array",
        lua.create_function(move |lua, value: Value| {
            let Value::Table(table) = value else {
                return Ok(false);
            };
            let marked = marks::contains(lua, &marks, &table)?;
            let array = matches!(shape(&table, marked), Ok(Shape::Array(_)));
            InterruptHandle::check_active()?;
            Ok(array)
        })?,
    )?;
    let marks = arrays.clone();
    exports.raw_set(
        "decode",
        lua.create_function(move |lua, value: Value| {
            InterruptHandle::check_active()?;
            let Value::String(text) = value else {
                return Err(Error::runtime("json.decode expects a string"));
            };
            let bytes = text.as_bytes();
            if bytes.len() > MAX_BYTES {
                return Err(Error::runtime("json.decode: document exceeds 16 MiB"));
            }
            let text = std::str::from_utf8(bytes.as_ref())
                .map_err(|_| Error::runtime("json.decode: document must be valid UTF-8"))?;
            let direct = marks::with(lua, &marks, |slots| {
                decode::decode(lua, &marks, slots, text.as_bytes())
            })?;
            let resume = match direct {
                decode::Outcome::Decoded(value) => {
                    InterruptHandle::check_active()?;
                    return Ok(value);
                }
                decode::Outcome::Declined(resume) => resume,
            };
            if let Some(message) = resume.and_then(|resume| resumed_error(text, &resume)) {
                InterruptHandle::check_active()?;
                return Err(Error::runtime(message));
            }
            reference_decode(lua, &marks, text)
        })?,
    )?;
    exports.raw_set(
        "array",
        lua.create_function(move |lua, value: Value| {
            let array = array_values(lua, value, "json.array")?;
            marks::insert(lua, &arrays, &array)?;
            Ok(array)
        })?,
    )?;
    exports.set_readonly(true);
    Ok(exports)
}

/// Encode a Luau value as `json.encode` in `@fino/json` does: the same shape
/// rules, and object keys sorted by their UTF-8 bytes at every level.
pub fn encode_json(lua: &Lua, value: Value) -> mlua::Result<Vec<u8>> {
    encode(lua, &marks::holder(lua)?, value)
}

/// Convert parsed JSON to Luau, preserving the shape of empty arrays.
///
/// An integer that a Luau number may not hold exactly is an error. `value` no
/// longer tells an integer beyond 64 bits from a number such as `1e22`, so
/// both are errors here.
pub fn json_to_luau(lua: &Lua, value: Json) -> mlua::Result<Value> {
    decode(lua, &marks::holder(lua)?, value, &LongIntegers::Unknown)
}

/// Convert `value`, which was parsed from the valid document `text`.
pub(crate) fn parsed_to_luau(lua: &Lua, value: Json, text: &[u8]) -> mlua::Result<Value> {
    let integers = LongIntegers::In(text, OnceCell::new());
    decode(lua, &marks::holder(lua)?, value, &integers)
}

/// Write a value that was parsed without `json.decode` as text for it. An
/// integer beyond 64 bits is already a double, and `json.decode` would accept
/// the exponent it is written with, so it is an error here.
#[cfg(feature = "mcp")]
pub(crate) fn text_to_decode(value: &impl Serialize) -> mlua::Result<String> {
    fn has_long_integer(value: &Json) -> bool {
        match value {
            Json::Number(number) => {
                number.is_f64()
                    && number
                        .as_f64()
                        .is_some_and(|number| LongIntegers::Unknown.contain(number))
            }
            Json::Array(values) => values.iter().any(has_long_integer),
            Json::Object(values) => values.values().any(has_long_integer),
            _ => false,
        }
    }
    let value = serde_json::to_value(value).map_err(Error::external)?;
    if has_long_integer(&value) {
        return Err(Error::runtime(format!("json.decode: {UNSAFE_INTEGER}")));
    }
    serde_json::to_string(&value).map_err(Error::external)
}

/// The integers of a document that do not fit in 64 bits. `serde_json` turns
/// them into doubles, as it does a number with a fraction or an exponent.
enum LongIntegers<'a> {
    Unknown,
    In(&'a [u8], OnceCell<HashSet<u64>>),
}

impl LongIntegers<'_> {
    /// Whether the document may have written this double as an integer.
    fn contain(&self, number: f64) -> bool {
        const BEYOND_U64: f64 = 18_446_744_073_709_551_616.0;
        const BELOW_I64: f64 = -9_223_372_036_854_775_808.0;
        if number > BELOW_I64 && number < BEYOND_U64 {
            return false;
        }
        match self {
            Self::Unknown => number.fract() == 0.0,
            Self::In(text, found) => found
                .get_or_init(|| long_integers(text))
                .contains(&number.to_bits()),
        }
    }
}

/// The bits of each integer in a valid document that has at least as many
/// digits as 2^63.
fn long_integers(text: &[u8]) -> HashSet<u64> {
    let mut found = HashSet::new();
    let mut at = 0;
    while let Some(&byte) = text.get(at) {
        let start = at;
        at += 1;
        match byte {
            b'"' => {
                while let Some(&byte) = text.get(at) {
                    at += if byte == b'\\' { 2 } else { 1 };
                    if byte == b'"' {
                        break;
                    }
                }
            }
            b'-' | b'0'..=b'9' => {
                let rest = &text[at..];
                at += rest
                    .iter()
                    .position(|byte| {
                        !matches!(byte, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
                    })
                    .unwrap_or(rest.len());
                let token = &text[start..at];
                if token.len() >= 19
                    && token[1..].iter().all(u8::is_ascii_digit)
                    && let Ok(token) = std::str::from_utf8(token)
                    && let Ok(number) = token.parse::<f64>()
                {
                    found.insert(number.to_bits());
                }
            }
            _ => {}
        }
    }
    found
}

fn encode(lua: &Lua, arrays: &Table, value: Value) -> mlua::Result<Vec<u8>> {
    // Only a Rust caller has an integer that a Luau number cannot hold.
    if let Value::Integer(integer) = value
        && integer as f64 as i128 != i128::from(integer)
    {
        return Err(Error::runtime(format!("json.encode: {UNSAFE_INTEGER}")));
    }
    let direct = marks::with(lua, arrays, |slots| {
        encode::encode(lua, arrays, slots, &value)
    })?;
    if let Some(bytes) = direct {
        InterruptHandle::check_active()?;
        return Ok(bytes);
    }
    reference_encode(lua, arrays, value)
}

fn reference_decode(lua: &Lua, arrays: &Table, text: &str) -> mlua::Result<Value> {
    let parsed = serde_json::from_str(text);
    InterruptHandle::check_active()?;
    let parsed = parsed.map_err(|error| Error::runtime(format!("json.decode: {error}")))?;
    let integers = LongIntegers::In(text.as_bytes(), OnceCell::new());
    decode(lua, arrays, parsed, &integers)
}

/// The reference parser's error for `text`, found without parsing what the
/// direct pass accepted before `resume`. `None` leaves the whole text to the
/// reference path: the rest of the document may be valid.
fn resumed_error(text: &str, resume: &decode::Resume) -> Option<String> {
    let opening = resume.opening.len();
    let mut stand_in = String::with_capacity(opening + text.len() - resume.at);
    stand_in.push_str(&resume.opening);
    stand_in.push_str(&text[resume.at..]);
    let error = serde_json::from_str::<Json>(&stand_in).err()?;
    // serde_json locates an error by its byte offset, as a line and a count
    // of bytes after that line's start. Find the offset in the stand-in, and
    // from it the offset and its line and column in the document.
    let (line, column) = (error.line(), error.column());
    let message = error.to_string();
    let code = message.strip_suffix(&format!(" at line {line} column {column}"))?;
    let line_start = match line.checked_sub(2) {
        None => 0,
        Some(earlier) => 1 + line_feeds(stand_in.as_bytes()).nth(earlier)?,
    };
    let offset = (line_start + column).checked_sub(opening)? + resume.at;
    let before = text.as_bytes().get(..offset)?;
    let line_start = before
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(0, |feed| feed + 1);
    let line = 1 + line_feeds(&before[..line_start]).count();
    let column = offset - line_start;
    Some(format!(
        "json.decode: {code} at line {line} column {column}"
    ))
}

/// The offsets of the line feeds in `bytes`.
fn line_feeds(bytes: &[u8]) -> impl Iterator<Item = usize> {
    bytes
        .iter()
        .enumerate()
        .filter(|&(_, &byte)| byte == b'\n')
        .map(|(offset, _)| offset)
}

fn reference_encode(lua: &Lua, arrays: &Table, value: Value) -> mlua::Result<Vec<u8>> {
    let state = Encoding {
        lua,
        arrays,
        active: RefCell::default(),
        copied: Cell::default(),
    };
    let mut bytes = Output(Vec::new());
    let result = serde_json::to_writer(&mut bytes, &state.value(value, 0));
    // Preserve cancellation raised inside the serializer.
    InterruptHandle::check_active()?;
    result.map_err(|error| Error::runtime(format!("json.encode: {error}")))?;
    Ok(bytes.0)
}

fn decode(lua: &Lua, arrays: &Table, value: Json, integers: &LongIntegers) -> mlua::Result<Value> {
    InterruptHandle::check_active()?;
    match value {
        Json::Null => Ok(Value::NULL),
        Json::Bool(value) => Ok(Value::Boolean(value)),
        Json::Number(value) => {
            let number = value
                .as_f64()
                .ok_or_else(|| Error::runtime("json.decode: number is out of range"))?;
            let safe = if value.is_f64() {
                !integers.contain(number)
            } else {
                number.abs() <= MAX_SAFE_INTEGER as f64
            };
            if !safe {
                return Err(Error::runtime(format!("json.decode: {UNSAFE_INTEGER}")));
            }
            Ok(Value::Number(number))
        }
        Json::String(text) => lua.create_string(text).map(Value::String),
        Json::Array(values) => {
            let table = lua.create_table_with_capacity(values.len(), 0)?;
            for (index, item) in values.into_iter().enumerate() {
                table.raw_set(index + 1, decode(lua, arrays, item, integers)?)?;
            }
            marks::insert(lua, arrays, &table)?;
            Ok(Value::Table(table))
        }
        Json::Object(values) => {
            let table = lua.create_table_with_capacity(0, values.len())?;
            for (key, item) in values {
                table.raw_set(key, decode(lua, arrays, item, integers)?)?;
            }
            Ok(Value::Table(table))
        }
    }
}

/// Write a finite number. A whole number that Luau may have rounded gets a
/// fraction or an exponent, so that it decodes again.
fn write_number<S: Serializer>(number: f64, serializer: S) -> Result<S::Ok, S::Error> {
    if number.fract() == 0.0 && number.abs() <= MAX_SAFE_INTEGER as f64 {
        serializer.serialize_i64(number as i64)
    } else {
        serializer.serialize_f64(number)
    }
}

struct Encoding<'a> {
    lua: &'a Lua,
    arrays: &'a Table,
    active: RefCell<HashSet<*const c_void>>,
    /// Bytes that the keys copied so far add to the output at the least.
    copied: Cell<usize>,
}

impl<'a> Encoding<'a> {
    fn value(&'a self, value: Value, depth: usize) -> Encoded<'a> {
        Encoded {
            state: self,
            value,
            depth,
        }
    }
}

struct Encoded<'a> {
    state: &'a Encoding<'a>,
    value: Value,
    depth: usize,
}

impl Serialize for Encoded<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        InterruptHandle::check_active().map_err(S::Error::custom)?;
        match &self.value {
            value if value.is_null() => serializer.serialize_unit(),
            Value::Boolean(value) => serializer.serialize_bool(*value),
            Value::Integer(i) => write_number(*i as f64, serializer),
            Value::Number(n) if !n.is_finite() => Err(S::Error::custom("numbers must be finite")),
            Value::Number(n) => write_number(*n, serializer),
            Value::String(text) => {
                serializer.serialize_str(&text.to_str().map_err(S::Error::custom)?)
            }
            Value::Table(table) => {
                if self.depth >= MAX_DEPTH {
                    return Err(S::Error::custom("JSON nesting exceeds 127 levels"));
                }
                let id = table.to_pointer();
                if !self.state.active.borrow_mut().insert(id) {
                    return Err(S::Error::custom("cyclic table"));
                }
                let result = self.table(table, serializer);
                self.state.active.borrow_mut().remove(&id);
                result
            }
            value => Err(S::Error::custom(format!(
                "cannot encode {}",
                value.type_name()
            ))),
        }
    }
}

impl Encoded<'_> {
    fn table<S: Serializer>(&self, table: &Table, serializer: S) -> Result<S::Ok, S::Error> {
        let marked =
            marks::contains(self.state.lua, self.state.arrays, table).map_err(S::Error::custom)?;
        let depth = self.depth + 1;
        let raised = |error| match error {
            // `encode` already wraps the Serde error in a runtime error.
            Error::RuntimeError(message) => S::Error::custom(message),
            other => S::Error::custom(other),
        };
        match shape(table, marked).map_err(raised)? {
            Shape::Array(len) => {
                let mut array = serializer.serialize_seq(Some(len))?;
                for index in 1..=len {
                    let item = table.raw_get(index).map_err(S::Error::custom)?;
                    array.serialize_element(&self.state.value(item, depth))?;
                }
                array.end()
            }
            Shape::Object => {
                let mut keys = Vec::new();
                table
                    .for_each::<mlua::LuaString, Value>(|key, _| {
                        InterruptHandle::check_active()?;
                        let key = key.as_bytes();
                        // Quotes, a colon and one byte of value. Each open
                        // object holds copies of its keys, so stop as soon as
                        // they cannot fit in the output.
                        let copied = self.state.copied.get().saturating_add(key.len() + 4);
                        if copied > MAX_BYTES {
                            return Err(Error::runtime(TOO_LARGE));
                        }
                        self.state.copied.set(copied);
                        keys.push(key.to_vec());
                        Ok(())
                    })
                    .map_err(raised)?;
                keys.sort_unstable();
                let mut object = serializer.serialize_map(None)?;
                for key in keys {
                    let key = self
                        .state
                        .lua
                        .create_string(key)
                        .map_err(S::Error::custom)?;
                    let value = table.raw_get(&key).map_err(S::Error::custom)?;
                    let key = key.to_str().map_err(S::Error::custom)?;
                    object.serialize_entry(key.as_ref(), &self.state.value(value, depth))?;
                }
                object.end()
            }
        }
    }
}

struct Output(Vec<u8>);

impl io::Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_BYTES - self.0.len() {
            return Err(io::Error::other(TOO_LARGE));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
