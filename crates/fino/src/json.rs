//! JSON over ordinary Luau values, with private weak markers for empty arrays.
use std::{cell::RefCell, collections::HashSet, ffi::c_void, io};

use mlua::{Error, Lua, Table, Value};
use serde::{
    Serialize, Serializer,
    ser::{Error as _, SerializeMap, SerializeSeq},
};
use serde_json::Value as Json;

use crate::{
    InterruptHandle,
    data_tables::{Shape, array_copy, array_marks, shape},
};

pub(crate) const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_DEPTH: usize = 127;
pub(crate) const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let arrays = array_marks(lua, "fino::json_arrays")?;
    let exports = lua.create_table()?;
    exports.raw_set("null", Value::NULL)?;
    let marks = arrays.clone();
    exports.raw_set(
        "encode",
        lua.create_function(move |lua, value: Value| lua.create_string(encode(&marks, value)?))?,
    )?;
    let marks = arrays.clone();
    exports.raw_set(
        "is_array",
        lua.create_function(move |_, value: Value| {
            let Value::Table(table) = value else {
                return Ok(false);
            };
            let marked: Option<bool> = marks.raw_get(&table)?;
            let array = matches!(shape(&table, marked.unwrap_or(false)), Ok(Shape::Array(_)));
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
            let parsed = serde_json::from_str(text);
            InterruptHandle::check_active()?;
            let parsed = parsed.map_err(|error| Error::runtime(format!("json.decode: {error}")))?;
            decode(lua, &marks, parsed)
        })?,
    )?;
    exports.raw_set(
        "array",
        lua.create_function(move |lua, value: Value| {
            array_copy(lua, value, &arrays, "json.array")
        })?,
    )?;
    exports.set_readonly(true);
    Ok(exports)
}

/// Encode a Luau value using the same shape rules as `@fino/json`.
pub fn encode_json(lua: &Lua, value: Value) -> mlua::Result<Vec<u8>> {
    encode(&array_marks(lua, "fino::json_arrays")?, value)
}

/// Convert parsed JSON to Luau, preserving the shape of empty arrays.
pub fn json_to_luau(lua: &Lua, value: Json) -> mlua::Result<Value> {
    decode(lua, &array_marks(lua, "fino::json_arrays")?, value)
}

fn encode(arrays: &Table, value: Value) -> mlua::Result<Vec<u8>> {
    let state = Encoding {
        arrays,
        active: RefCell::default(),
    };
    let mut bytes = Output(Vec::new());
    let result = serde_json::to_writer(&mut bytes, &state.value(value, 0));
    // Preserve cancellation raised inside the serializer.
    InterruptHandle::check_active()?;
    result.map_err(|error| Error::runtime(format!("json.encode: {error}")))?;
    Ok(bytes.0)
}

fn number(n: f64) -> Result<f64, &'static str> {
    if !n.is_finite() {
        Err("numbers must be finite")
    } else if n.fract() == 0.0 && n.abs() > MAX_SAFE_INTEGER as f64 {
        Err("number with no fractional part is outside the safe JSON integer range")
    } else {
        Ok(n)
    }
}

fn decode(lua: &Lua, arrays: &Table, value: Json) -> mlua::Result<Value> {
    InterruptHandle::check_active()?;
    match value {
        Json::Null => Ok(Value::NULL),
        Json::Bool(value) => Ok(Value::Boolean(value)),
        Json::Number(value) => {
            let n = value
                .as_f64()
                .ok_or_else(|| Error::runtime("json.decode: number is out of range"))?;
            Ok(Value::Number(number(n).map_err(|message| {
                Error::runtime(format!("json.decode: {message}"))
            })?))
        }
        Json::String(text) => lua.create_string(text).map(Value::String),
        Json::Array(values) => {
            let table = lua.create_table_with_capacity(values.len(), 0)?;
            for (index, item) in values.into_iter().enumerate() {
                table.raw_set(index + 1, decode(lua, arrays, item)?)?;
            }
            arrays.raw_set(&table, true)?;
            Ok(Value::Table(table))
        }
        Json::Object(values) => {
            let table = lua.create_table_with_capacity(0, values.len())?;
            for (key, item) in values {
                table.raw_set(key, decode(lua, arrays, item)?)?;
            }
            Ok(Value::Table(table))
        }
    }
}

struct Encoding<'a> {
    arrays: &'a Table,
    active: RefCell<HashSet<*const c_void>>,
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
            Value::Integer(i) => {
                number(*i as f64).map_err(S::Error::custom)?;
                serializer.serialize_i64(i64::from(*i))
            }
            Value::Number(n) => {
                let n = number(*n).map_err(S::Error::custom)?;
                if n.fract() == 0.0 {
                    serializer.serialize_i64(n as i64)
                } else {
                    serializer.serialize_f64(n)
                }
            }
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
        let marked: Option<bool> = self.state.arrays.raw_get(table).map_err(S::Error::custom)?;
        let depth = self.depth + 1;
        let shape = shape(table, marked.unwrap_or(false)).map_err(|error| match error {
            // `encode` already wraps the Serde error in a runtime error.
            Error::RuntimeError(message) => S::Error::custom(message),
            other => S::Error::custom(other),
        })?;
        match shape {
            Shape::Array(len) => {
                let mut array = serializer.serialize_seq(Some(len))?;
                for index in 1..=len {
                    let item = table.raw_get(index).map_err(S::Error::custom)?;
                    array.serialize_element(&self.state.value(item, depth))?;
                }
                array.end()
            }
            Shape::Object => {
                let mut object = serializer.serialize_map(None)?;
                for pair in table.pairs::<mlua::LuaString, Value>() {
                    let (key, value) = pair.map_err(S::Error::custom)?;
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
            return Err(io::Error::other("encoded document exceeds 16 MiB"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
