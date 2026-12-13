//! Shared spelling of names and scalar values for REPL output.
use full_moon::{LuaVersion, tokenizer::Symbol};
use mlua::Value;

pub(crate) fn identifier_chars(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte == b'_' || byte.is_ascii_alphabetic())
        && bytes.all(|byte| byte == b'_' || byte.is_ascii_alphanumeric())
}

pub(crate) fn identifier(name: &str) -> bool {
    identifier_chars(name) && Symbol::from_str(name, LuaVersion::luau()).is_none()
}

/// Format one value without following references or calling user metamethods.
pub(crate) fn scalar(value: &Value) -> mlua::Result<String> {
    match value {
        Value::Nil
        | Value::Boolean(_)
        | Value::Integer(_)
        | Value::Number(_)
        | Value::Vector(_) => value.to_string(),
        Value::String(s) => Ok(format!("{s:?}")),
        other => Ok(format!("#<{}>", other.type_name())),
    }
}
