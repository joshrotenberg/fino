//! A bounded, single-match search over UTF-8 text.
use ::regex::RegexBuilder;
use mlua::{Error, Lua, Table, Value};

use crate::InterruptHandle;

const MAX_PATTERN_BYTES: usize = 4 * 1024;
const MAX_TEXT_BYTES: usize = 1024 * 1024;
const MAX_COMPILED_SIZE: u64 = 4 * 1024 * 1024;
// Retain the prior 1 MiB compiled-size ceiling at the largest input.
const SEARCH_SIZE_BUDGET: u64 = 1024 * 1024 * MAX_TEXT_BYTES as u64;

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let exports = lua.create_table()?;
    exports.raw_set("find", lua.create_function(find)?)?;
    exports.set_readonly(true);
    Ok(exports)
}

fn find(lua: &Lua, (pattern, text): (Value, Value)) -> mlua::Result<Option<Table>> {
    InterruptHandle::check_active()?;
    let (Value::String(pattern), Value::String(text)) = (pattern, text) else {
        return Err(Error::runtime(
            "regex.find expects a pattern string and a text string",
        ));
    };
    if pattern.as_bytes().len() > MAX_PATTERN_BYTES {
        return Err(Error::runtime("regex.find: pattern exceeds 4 KiB"));
    }
    if text.as_bytes().len() > MAX_TEXT_BYTES {
        return Err(Error::runtime("regex.find: text exceeds 1 MiB"));
    }
    let pattern = pattern
        .to_str()
        .map_err(|_| Error::runtime("regex.find: pattern must be valid UTF-8"))?;
    let text = text
        .to_str()
        .map_err(|_| Error::runtime("regex.find: text must be valid UTF-8"))?;
    let compiled_size = MAX_COMPILED_SIZE.min(SEARCH_SIZE_BUDGET / text.len().max(1) as u64);
    let re = RegexBuilder::new(&pattern)
        .size_limit(compiled_size as usize)
        .build();
    InterruptHandle::check_active()?;
    let re = re.map_err(|error| {
        let hint = if matches!(error, ::regex::Error::CompiledTooBig(_)) {
            " If ASCII is sufficient, try a narrower class such as [A-Za-z0-9_]."
        } else {
            ""
        };
        Error::runtime(format!("regex.find: {error}{hint}"))
    })?;
    let found = re.find(&text);
    InterruptHandle::check_active()?;
    let Some(found) = found else {
        return Ok(None);
    };

    let result = lua.create_table_with_capacity(0, 3)?;
    result.raw_set("start", found.start() + 1)?;
    result.raw_set("finish", found.end())?;
    result.raw_set("text", lua.create_string(found.as_str())?)?;
    result.set_readonly(true);
    Ok(Some(result))
}
