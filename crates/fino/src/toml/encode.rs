use std::{
    collections::HashSet,
    ffi::c_void,
    fmt::{self, Write},
};

use mlua::{Error, Lua, LuaString, Table, UserData, UserDataFields, Value};
use toml::value::Datetime;
use toml_writer::TomlWrite;

use super::{MAX_BYTES, MAX_VALUE_DEPTH};
use crate::{
    InterruptHandle,
    data_tables::{Shape, shape},
    json::MAX_SAFE_INTEGER,
};

pub(super) struct DateLiteral(LuaString);
impl UserData for DateLiteral {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("text", |_, value| Ok(value.0.clone()));
    }
}

pub(super) fn datetime(_: &Lua, value: Value) -> mlua::Result<DateLiteral> {
    InterruptHandle::check_active()?;
    let Value::String(text) = value else {
        return Err(Error::runtime("toml.datetime expects a string"));
    };
    if text.as_bytes().len() > MAX_BYTES {
        return Err(Error::runtime("toml.datetime: literal exceeds 16 MiB"));
    }
    text.to_str()?
        .parse::<Datetime>()
        .map_err(|error| Error::runtime(format!("toml.datetime: {error}")))?;
    Ok(DateLiteral(text))
}

pub(super) fn document(lua: &Lua, value: Value, arrays: &Table) -> mlua::Result<LuaString> {
    InterruptHandle::check_active()?;
    let Value::Table(table) = value else {
        return Err(Error::runtime("toml.encode expects a document table"));
    };
    let mut writer = Encoder {
        output: Output(String::new()),
        arrays,
        active: HashSet::new(),
    };
    writer.table(table, 0, &ValuePath::Root)?;
    lua.create_string(writer.output.0)
}

struct Output(String);

impl Output {
    fn text(
        &self,
        text: &LuaString,
        path: &ValuePath<'_>,
        invalid_utf8: &str,
    ) -> mlua::Result<mlua::BorrowedStr> {
        if text.as_bytes().len() > MAX_BYTES - self.0.len() {
            return Err(limit(fmt::Error));
        }
        text.to_str().map_err(|_| path.error(invalid_utf8))
    }
}

impl Write for Output {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if text.len() > MAX_BYTES - self.0.len() {
            return Err(fmt::Error);
        }
        self.0.push_str(text);
        Ok(())
    }
}

fn limit(_: fmt::Error) -> Error {
    Error::runtime("toml.encode: document exceeds 16 MiB")
}

enum ValuePath<'a> {
    Root,
    Key(&'a Self, &'a str),
    Index(&'a Self, usize),
}

impl ValuePath<'_> {
    fn error(&self, message: &str) -> Error {
        Error::runtime(format!("toml.encode: {self}: {message}"))
    }
}

impl fmt::Display for ValuePath<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Root => f.write_str("$"),
            Self::Index(parent, index) => write!(f, "{parent}[{index}]"),
            Self::Key(parent, key) => {
                write!(f, "{parent}[\"")?;
                let mut chars = key.chars();
                for ch in chars.by_ref().take(32).flat_map(char::escape_debug) {
                    f.write_char(ch)?;
                }
                if chars.next().is_some() {
                    f.write_str("…")?;
                }
                f.write_str("\"]")
            }
        }
    }
}

struct Encoder<'a> {
    output: Output,
    arrays: &'a Table,
    active: HashSet<*const c_void>,
}

impl Encoder<'_> {
    fn value(&mut self, value: Value, depth: u32, path: &ValuePath<'_>) -> mlua::Result<()> {
        InterruptHandle::check_active()?;
        if depth > MAX_VALUE_DEPTH {
            return Err(Error::runtime(
                "toml.encode: value nesting exceeds 64 levels",
            ));
        }
        match value {
            Value::String(text) => {
                let text = self
                    .output
                    .text(&text, path, "string value must be valid UTF-8")?;
                self.output.value(text.as_ref())
            }
            Value::Boolean(value) => self.output.value(value),
            Value::Integer(value) if (-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(&value) => {
                self.output.value(value)
            }
            Value::Integer(value) => self.output.value(value as f64),
            Value::Number(value)
                if value != 0.0
                    && value.fract() == 0.0
                    && value.abs() <= MAX_SAFE_INTEGER as f64 =>
            {
                self.output.value(value as i64)
            }
            Value::Number(value) if value.is_nan() => self.output.write_str("nan"),
            Value::Number(value) => self.output.value(value),
            Value::Table(table) => return self.table(table, depth, path),
            Value::UserData(data) if data.is::<DateLiteral>() => {
                let literal = data.borrow::<DateLiteral>()?;
                let text =
                    self.output
                        .text(&literal.0, path, "datetime literal must be valid UTF-8")?;
                self.output.write_str(text.as_ref())
            }
            other => {
                return Err(Error::runtime(format!(
                    "toml.encode: cannot encode {}",
                    other.type_name()
                )));
            }
        }
        .map_err(limit)
    }

    fn table(&mut self, table: Table, depth: u32, path: &ValuePath<'_>) -> mlua::Result<()> {
        let id = table.to_pointer();
        if !self.active.insert(id) {
            return Err(Error::runtime("toml.encode: cyclic table"));
        }
        let marked: Option<bool> = self.arrays.raw_get(&table)?;
        let shape = shape(&table, marked.unwrap_or(false)).map_err(|error| match error {
            Error::RuntimeError(message) => path.error(&message),
            other => other,
        })?;
        match shape {
            Shape::Array(_) if depth == 0 => {
                return Err(Error::runtime(
                    "toml.encode expects a string-keyed document",
                ));
            }
            Shape::Array(len) => {
                self.output.open_array().map_err(limit)?;
                for index in 1..=len {
                    if index > 1 {
                        self.output.val_sep().map_err(limit)?;
                    }
                    self.value(
                        table.raw_get(index)?,
                        depth + 1,
                        &ValuePath::Index(path, index),
                    )?;
                }
                self.output.close_array().map_err(limit)?;
            }
            Shape::Object => {
                if depth != 0 {
                    self.output.open_inline_table().map_err(limit)?;
                }
                for (index, pair) in table.pairs::<LuaString, Value>().enumerate() {
                    let (key, value) = pair?;
                    if index != 0 && depth != 0 {
                        self.output.val_sep().map_err(limit)?;
                    }
                    let key = self
                        .output
                        .text(&key, path, "table key must be valid UTF-8")?;
                    self.output.key(key.as_ref()).map_err(limit)?;
                    self.output.write_str(" = ").map_err(limit)?;
                    self.value(value, depth + 1, &ValuePath::Key(path, key.as_ref()))?;
                    if depth == 0 {
                        self.output.newline().map_err(limit)?;
                    }
                }
                if depth != 0 {
                    self.output.close_inline_table().map_err(limit)?;
                }
            }
        }
        self.active.remove(&id);
        Ok(())
    }
}
