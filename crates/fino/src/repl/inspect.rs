//! Shallow inspection and dotted member lookup in the running VM.
use std::collections::HashSet;

use mlua::Value;

use super::Repl;
use full_moon::{
    LuaVersion,
    tokenizer::{Lexer, LexerResult, TokenType},
};

fn identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte == b'_' || byte.is_ascii_alphabetic())
        && bytes.all(|byte| byte == b'_' || byte.is_ascii_alphanumeric())
        && !matches!(
            name,
            "and"
                | "break"
                | "do"
                | "else"
                | "elseif"
                | "end"
                | "false"
                | "for"
                | "function"
                | "if"
                | "in"
                | "local"
                | "nil"
                | "not"
                | "or"
                | "repeat"
                | "return"
                | "then"
                | "true"
                | "until"
                | "while"
        )
}

/// Format one value without following references or calling user metamethods.
fn scalar(value: &Value) -> mlua::Result<String> {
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

pub(super) fn inspect(value: &Value) -> mlua::Result<String> {
    let Value::Table(table) = value else {
        return scalar(value);
    };
    let mut fields = Vec::new();
    table.for_each::<Value, Value>(|key, value| {
        let key = if let Value::String(s) = &key
            && let Ok(text) = s.to_str()
            && identifier(&text)
        {
            text.to_owned()
        } else {
            format!("[{}]", scalar(&key)?)
        };
        fields.push(format!("  {key} = {}", scalar(&value)?));
        Ok(())
    })?;
    fields.sort_unstable();
    fields.insert(0, "table".to_owned());
    Ok(fields.join("\n"))
}

/// Complete only identifiers and dots at the end of a Luau token sequence.
fn dotted_token(line: &str, cursor: usize) -> Option<(usize, &str, &str)> {
    let text = &line[..cursor];
    let start = text
        .bytes()
        .rposition(|byte| !(byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'.'))
        .map_or(0, |offset| offset + 1);
    let (path, prefix) = text[start..].rsplit_once('.')?;
    if !path.split('.').all(identifier) || !(prefix.is_empty() || identifier(prefix)) {
        return None;
    }
    let LexerResult::Ok(tokens) = Lexer::new(text, LuaVersion::luau()).collect() else {
        return None;
    };
    let mut suffix = tokens.iter().filter(|token| {
        !matches!(token.token_type(), TokenType::Eof) && token.end_position().bytes() > start
    });
    let first = suffix.next()?;
    (first.start_position().bytes() == start
        && matches!(first.token_type(), TokenType::Identifier { .. })
        && suffix.all(|token| {
            matches!(
                token.token_type(),
                TokenType::Identifier { .. }
                    | TokenType::Symbol {
                        symbol: full_moon::tokenizer::Symbol::Dot
                    }
            )
        }))
    .then_some((start, path, prefix))
}

impl Repl {
    /// Complete the dotted name ending at the byte offset `cursor`. The first
    /// result is the byte offset to replace, the second is the list of complete
    /// names, sorted for display. Strings and comments have no completions.
    ///
    /// Roots are live prompt bindings, exports, or builtin names. Only
    /// directly stored table members with valid Luau identifiers are suggested.
    /// Completion does not evaluate expressions or invoke user metamethods.
    pub fn complete(&self, line: &str, cursor: usize) -> mlua::Result<(usize, Vec<String>)> {
        if !line.is_char_boundary(cursor) {
            return Ok((0, Vec::new()));
        }
        let Some((start, path, prefix)) = dotted_token(line, cursor) else {
            return Ok((cursor, Vec::new()));
        };
        let mut parts = path.split('.');
        let mut value = self.root_value(parts.next().unwrap())?;
        for field in parts {
            let Value::Table(table) = value else {
                return Ok((cursor, Vec::new()));
            };
            value = table.raw_get(field)?;
        }
        let Value::Table(table) = value else {
            return Ok((cursor, Vec::new()));
        };
        let mut candidates = Vec::new();
        table.for_each::<Value, Value>(|key, _| {
            if let Value::String(key) = key
                && let Ok(key) = key.to_str()
                && key.starts_with(prefix)
                && identifier(&key)
            {
                candidates.push(format!("{path}.{key}"));
            }
            Ok(())
        })?;
        candidates.sort_unstable();
        Ok((start, candidates))
    }

    fn root_value(&self, name: &str) -> mlua::Result<Value> {
        let binding: Value = self.environment.raw_get(name)?;
        if !binding.is_nil() {
            return Ok(binding);
        }
        let export: Value = self.exports.raw_get(name)?;
        if !export.is_nil() {
            return Ok(export);
        }
        // Follow table fallbacks without invoking a host's getter.
        let mut env = self.parent.clone();
        let mut seen = HashSet::new();
        while seen.insert(env.to_pointer()) {
            let value = env.raw_get::<Value>(name)?;
            if !value.is_nil() {
                return Ok(value);
            }
            let Some(meta) = env.metatable() else { break };
            let Value::Table(parent) = meta.raw_get("__index")? else {
                break;
            };
            env = parent;
        }
        Ok(Value::Nil)
    }
}
