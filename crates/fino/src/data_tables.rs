//! Array shapes shared by the JSON, TOML and YAML codecs, and where an
//! encoder found a problem.
use std::fmt::{self, Write};

use crate::{InterruptHandle, array_marks};
use mlua::{Error, Lua, Table, Value};

pub(crate) enum Shape {
    Object,
    Array(usize),
}

pub(crate) fn shape(table: &Table, marked: bool) -> mlua::Result<Shape> {
    let mut strings = false;
    let mut max_index = 0;
    let mut indices = 0;
    table.for_each::<Value, Value>(|key, _| {
        InterruptHandle::check_active()?;
        let index = match key {
            Value::String(_) => {
                strings = true;
                return Ok(());
            }
            Value::Integer(i) if i > 0 => {
                usize::try_from(i).map_err(|_| Error::runtime("array index is too large"))?
            }
            Value::Number(n) if n >= 1.0 && n.fract() == 0.0 && n <= usize::MAX as f64 => {
                n as usize
            }
            _ => {
                return Err(Error::runtime(
                    "expected a string key or positive array index",
                ));
            }
        };
        max_index = max_index.max(index);
        indices += 1;
        Ok(())
    })?;
    if marked || indices != 0 {
        if strings || max_index != indices {
            return Err(Error::runtime(
                "expected a dense array without extra fields",
            ));
        }
        Ok(Shape::Array(indices))
    } else {
        Ok(Shape::Object)
    }
}

/// A shallow copy of a dense array, or an empty table for nil, marked as a
/// list.
pub(crate) fn array_copy(lua: &Lua, value: Value, function: &str) -> mlua::Result<Table> {
    InterruptHandle::check_active()?;
    let values = match value {
        Value::Nil => None,
        Value::Table(values) => Some(values),
        _ => return Err(Error::runtime(format!("{function} expects a table or nil"))),
    };
    let size = if let Some(values) = &values {
        let Shape::Array(size) = shape(values, true)? else {
            unreachable!()
        };
        size
    } else {
        0
    };
    let array = lua.create_table_with_capacity(size, 0)?;
    if let Some(values) = values {
        for index in 1..=size {
            InterruptHandle::check_active()?;
            array.raw_set(index, values.raw_get::<Value>(index)?)?;
        }
    }
    array_marks::insert(&array);
    Ok(array)
}

/// Where a value stands in the document that an encoder writes.
pub(crate) enum ValuePath<'a> {
    /// The document, and the function that names itself in errors.
    Root(&'static str),
    Key(&'a Self, &'a str),
    Index(&'a Self, usize),
}

impl ValuePath<'_> {
    pub(crate) fn error(&self, message: &str) -> Error {
        Error::runtime(format!("{}: {self}: {message}", self.function()))
    }

    fn function(&self) -> &'static str {
        match self {
            Self::Root(function) => function,
            Self::Key(parent, _) | Self::Index(parent, _) => parent.function(),
        }
    }
}

impl fmt::Display for ValuePath<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Root(_) => f.write_str("$"),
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
