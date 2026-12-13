//! Shallow inspection and name completion in the running VM.
use std::collections::HashSet;

use mlua::{Table, Value};

use super::Repl;
use full_moon::{
    LuaVersion,
    tokenizer::{Lexer, LexerResult, Symbol, TokenType},
};

fn identifier_chars(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte == b'_' || byte.is_ascii_alphabetic())
        && bytes.all(|byte| byte == b'_' || byte.is_ascii_alphanumeric())
}

fn identifier(name: &str) -> bool {
    identifier_chars(name)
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
fn completion_token(line: &str, cursor: usize) -> Option<(usize, Option<&str>, &str)> {
    let text = &line[..cursor];
    let LexerResult::Ok(tokens) = Lexer::new(text, LuaVersion::luau()).collect() else {
        return None;
    };
    let mut significant = tokens.iter().rev().filter(|token| {
        !token.token_type().is_trivia() && !matches!(token.token_type(), TokenType::Eof)
    });
    let last = significant.next()?;
    if last.end_position().bytes() != cursor {
        return None;
    }
    let start = last.start_position().bytes();
    let word = &text[start..];
    // A partial name such as "for" in "formatPrice" can lex as a keyword.
    if matches!(
        last.token_type(),
        TokenType::Identifier { .. } | TokenType::Symbol { .. }
    ) && identifier_chars(word)
    {
        match significant.next().map(|token| token.token_type()) {
            Some(TokenType::Symbol {
                symbol: Symbol::Colon | Symbol::TwoColons,
            }) => return None,
            Some(TokenType::Symbol {
                symbol: Symbol::Dot,
            }) => {}
            _ => {
                // The editor replaces only up to the cursor. Leave a partially
                // traversed identifier intact rather than duplicating its suffix.
                if line[cursor..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                    return None;
                }
                return Some((start, None, word));
            }
        }
    }
    let start = text
        .bytes()
        .rposition(|byte| !(byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'.'))
        .map_or(0, |offset| offset + 1);
    let (path, prefix) = text[start..].rsplit_once('.')?;
    if !path.split('.').all(identifier) || !(prefix.is_empty() || identifier(prefix)) {
        return None;
    }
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
                        symbol: Symbol::Dot
                    }
            )
        }))
    .then_some((start, Some(path), prefix))
}

fn matching_names(table: &Table, prefix: &str, mut add: impl FnMut(&str)) -> mlua::Result<()> {
    table.for_each::<Value, Value>(|key, _| {
        if let Value::String(key) = key
            && let Ok(key) = key.to_str()
            && key.starts_with(prefix)
            && identifier(&key)
        {
            add(&key);
        }
        Ok(())
    })
}

impl Repl {
    /// Complete the bare or dotted name ending at the byte offset `cursor`. The first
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
        let Some((start, path, prefix)) = completion_token(line, cursor) else {
            return Ok((cursor, Vec::new()));
        };
        let mut candidates = Vec::new();
        let Some(path) = path else {
            self.visit_root_tables(|table| {
                matching_names(table, prefix, |key| candidates.push(key.to_owned()))?;
                Ok(true)
            })?;
            candidates.sort_unstable();
            candidates.dedup();
            return Ok((start, candidates));
        };

        let mut parts = path.split('.');
        let root = parts.next().unwrap();
        let mut value = Value::Nil;
        self.visit_root_tables(|table| {
            value = table.raw_get(root)?;
            Ok(value.is_nil())
        })?;
        for field in parts {
            let Value::Table(table) = value else {
                return Ok((cursor, Vec::new()));
            };
            value = table.raw_get(field)?;
        }
        let Value::Table(table) = value else {
            return Ok((cursor, Vec::new()));
        };
        matching_names(&table, prefix, |key| {
            candidates.push(format!("{path}.{key}"))
        })?;
        candidates.sort_unstable();
        Ok((start, candidates))
    }

    // Follow evaluation order, stopping when the visitor returns false. Only
    // table-valued fallbacks can be inspected without executing a host getter.
    fn visit_root_tables(
        &self,
        mut visit: impl FnMut(&Table) -> mlua::Result<bool>,
    ) -> mlua::Result<()> {
        if !visit(&self.environment)? || !visit(&self.exports)? {
            return Ok(());
        }
        let mut env = self.parent.clone();
        let mut seen = HashSet::new();
        while seen.insert(env.to_pointer()) && visit(&env)? {
            let Some(meta) = env.metatable() else { break };
            let Value::Table(parent) = meta.raw_get("__index")? else {
                break;
            };
            env = parent;
        }
        Ok(())
    }
}
