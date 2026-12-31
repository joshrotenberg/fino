//! Bounded searches and replacement over UTF-8 text.
use ::regex::{Captures, Regex, RegexBuilder};
use mlua::{Error, Function, Lua, LuaString, Table, Value};

use crate::{InterruptHandle, stdlib::interpreting};

const MAX_PATTERN_BYTES: usize = 4 * 1024;
const MAX_TEXT_BYTES: usize = 1024 * 1024;
const MAX_COMPILED_SIZE: u64 = 4 * 1024 * 1024;
// Retain the prior 1 MiB compiled-size ceiling at the largest input.
const SEARCH_SIZE_BUDGET: u64 = 1024 * 1024 * MAX_TEXT_BYTES as u64;
/// The search for groups can need memory for each group at each step of the pattern.
const MAX_GROUPS: usize = 100;
/// Matches and groups that one result can hold.
const MAX_CAPTURES: usize = 500_000;
/// Text that one result can hold. Nested groups repeat the text around them.
const MAX_RESULT_BYTES: usize = 16 * 1024 * 1024;

const REPLACE: &str = include_str!("regex/replace.luau");

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let exports = lua.create_table()?;
    exports.raw_set("find", lua.create_function(find)?)?;
    exports.raw_set(
        "find_all",
        lua.create_function(|lua, (pattern, text): (Value, Value)| {
            find_all(lua, "regex.find_all", &pattern, &text)
        })?,
    )?;
    exports.raw_set("replace_all", replace_all(lua)?)?;
    exports.set_readonly(true);
    Ok(exports)
}

fn replace_all(lua: &Lua) -> mlua::Result<Function> {
    let matches = lua.create_function(|lua, (pattern, text): (Value, Value)| {
        find_all(lua, "regex.replace_all", &pattern, &text)
    })?;
    let _interpreting = interpreting(lua, REPLACE);
    lua.load(REPLACE)
        .set_name("@@fino/regex/replace.luau")
        .call((lua.create_function(expand_all)?, matches, MAX_RESULT_BYTES))
}

/// Check the inputs of `operation` and compile its pattern.
fn compile(operation: &str, pattern: &LuaString, text: &LuaString) -> mlua::Result<Regex> {
    if pattern.as_bytes().len() > MAX_PATTERN_BYTES {
        return Err(Error::runtime(format!(
            "{operation}: pattern exceeds 4 KiB"
        )));
    }
    if text.as_bytes().len() > MAX_TEXT_BYTES {
        return Err(Error::runtime(format!("{operation}: text exceeds 1 MiB")));
    }
    let pattern = pattern
        .to_str()
        .map_err(|_| Error::runtime(format!("{operation}: pattern must be valid UTF-8")))?;
    let text = text
        .to_str()
        .map_err(|_| Error::runtime(format!("{operation}: text must be valid UTF-8")))?;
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
        Error::runtime(format!("{operation}: {error}{hint}"))
    })?;
    if re.captures_len() - 1 > MAX_GROUPS {
        return Err(Error::runtime(format!(
            "{operation}: pattern has more than {MAX_GROUPS} groups. Write (?:...) for a group that you do not read."
        )));
    }
    Ok(re)
}

/// Builds the match tables of one result, up to its limits.
struct Matches<'a> {
    lua: &'a Lua,
    operation: &'static str,
    names: Vec<Option<&'a str>>,
    /// The groups of every match of a pattern that has none.
    no_groups: Option<Table>,
    captures: usize,
    bytes: usize,
}

impl<'a> Matches<'a> {
    fn new(lua: &'a Lua, operation: &'static str, re: &'a Regex) -> mlua::Result<Self> {
        let names: Vec<_> = re.capture_names().skip(1).collect();
        let no_groups = if names.is_empty() {
            let table = lua.create_table()?;
            table.set_readonly(true);
            Some(table)
        } else {
            None
        };
        Ok(Self {
            lua,
            operation,
            names,
            no_groups,
            captures: 0,
            bytes: 0,
        })
    }

    fn text(&mut self, text: &str) -> mlua::Result<LuaString> {
        self.captures += 1;
        self.bytes += text.len();
        if self.captures > MAX_CAPTURES {
            return Err(Error::runtime(format!(
                "{}: more than {MAX_CAPTURES} matches and groups",
                self.operation
            )));
        }
        if self.bytes > MAX_RESULT_BYTES {
            return Err(Error::runtime(format!(
                "{}: matches and groups exceed 16 MiB",
                self.operation
            )));
        }
        self.lua.create_string(text)
    }

    fn table(&mut self, found: ::regex::Match, groups: Table) -> mlua::Result<Table> {
        let result = self.lua.create_table_with_capacity(0, 4)?;
        result.raw_set("start", found.start() + 1)?;
        result.raw_set("finish", found.end())?;
        result.raw_set("text", self.text(found.as_str())?)?;
        result.raw_set("groups", groups)?;
        result.set_readonly(true);
        Ok(result)
    }

    fn with_groups(&mut self, captures: &Captures) -> mlua::Result<Table> {
        let named = self.names.iter().flatten().count();
        let groups = self
            .lua
            .create_table_with_capacity(self.names.len(), named)?;
        for index in 0..self.names.len() {
            let Some(group) = captures.get(index + 1) else {
                continue;
            };
            let text = self.text(group.as_str())?;
            if let Some(name) = self.names[index] {
                groups.raw_set(name, &text)?;
            }
            groups.raw_set(index + 1, text)?;
        }
        groups.set_readonly(true);
        self.table(captures.get_match(), groups)
    }
}

fn find(lua: &Lua, (pattern, text): (Value, Value)) -> mlua::Result<Option<Table>> {
    InterruptHandle::check_active()?;
    let (Value::String(pattern), Value::String(text)) = (pattern, text) else {
        return Err(Error::runtime(
            "regex.find expects a pattern string and a text string",
        ));
    };
    let re = compile("regex.find", &pattern, &text)?;
    let text = text.to_str()?;
    let mut matches = Matches::new(lua, "regex.find", &re)?;
    // Finding the groups costs more than finding the match.
    if let Some(groups) = matches.no_groups.clone() {
        let found = re.find(&text);
        InterruptHandle::check_active()?;
        return found.map(|found| matches.table(found, groups)).transpose();
    }
    let captures = re.captures(&text);
    InterruptHandle::check_active()?;
    captures
        .map(|captures| matches.with_groups(&captures))
        .transpose()
}

fn find_all(
    lua: &Lua,
    operation: &'static str,
    pattern: &Value,
    text: &Value,
) -> mlua::Result<Table> {
    InterruptHandle::check_active()?;
    let (Value::String(pattern), Value::String(text)) = (pattern, text) else {
        return Err(Error::runtime(format!(
            "{operation} expects a pattern string and a text string"
        )));
    };
    let re = compile(operation, pattern, text)?;
    let text = text.to_str()?;
    let mut matches = Matches::new(lua, operation, &re)?;
    let result = lua.create_table()?;
    if let Some(groups) = matches.no_groups.clone() {
        for found in re.find_iter(&text) {
            InterruptHandle::check_active()?;
            result.raw_push(matches.table(found, groups.clone())?)?;
        }
    } else {
        for captures in re.captures_iter(&text) {
            InterruptHandle::check_active()?;
            result.raw_push(matches.with_groups(&captures)?)?;
        }
    }
    InterruptHandle::check_active()?;
    Ok(result)
}

/// A piece of a replacement template.
#[derive(Debug, PartialEq)]
enum Piece<'a> {
    Text(&'a [u8]),
    Group(usize),
}

/// Read `$1`, `${1}`, `${name}` and `$$`. A reference to a group that the
/// pattern does not have is an error, so a typing mistake cannot delete text.
fn parse_template<'a>(re: &Regex, template: &'a [u8]) -> Result<Vec<Piece<'a>>, String> {
    let mut pieces = Vec::new();
    let mut rest = template;
    while let Some(dollar) = rest.iter().position(|&byte| byte == b'$') {
        if dollar > 0 {
            pieces.push(Piece::Text(&rest[..dollar]));
        }
        let after = &rest[dollar + 1..];
        let digits = after.iter().take_while(|byte| byte.is_ascii_digit());
        let (name, length) = match after.first() {
            Some(b'$') => {
                pieces.push(Piece::Text(b"$"));
                rest = &after[1..];
                continue;
            }
            Some(b'0'..=b'9') => {
                let length = digits.count();
                (&after[..length], length)
            }
            Some(b'{') => {
                let end = after.iter().position(|&byte| byte == b'}');
                let end = end.ok_or("the replacement has ${ without }")?;
                (&after[1..end], end + 1)
            }
            _ => {
                return Err(
                    "a $ in the replacement needs a group, as in $1 or ${name}. Write $$ for a dollar sign"
                        .into(),
                );
            }
        };
        let name = String::from_utf8_lossy(name);
        let group = if name.starts_with(|first: char| first.is_ascii_digit()) {
            name.parse().ok().filter(|&index| index < re.captures_len())
        } else {
            re.capture_names().position(|group| group == Some(&name))
        };
        let group = group
            .ok_or_else(|| format!("the pattern has no group {name:?} for the replacement"))?;
        pieces.push(Piece::Group(group));
        rest = &after[length..];
    }
    if !rest.is_empty() {
        pieces.push(Piece::Text(rest));
    }
    Ok(pieces)
}

fn expand_all(
    lua: &Lua,
    (pattern, text, template): (Value, Value, Value),
) -> mlua::Result<LuaString> {
    InterruptHandle::check_active()?;
    let (Value::String(pattern), Value::String(text), Value::String(template)) =
        (pattern, text, template)
    else {
        return Err(Error::runtime(
            "regex.replace_all expects a pattern string, a text string and a replacement string or function",
        ));
    };
    if template.as_bytes().len() > MAX_TEXT_BYTES {
        return Err(Error::runtime(
            "regex.replace_all: replacement exceeds 1 MiB",
        ));
    }
    let re = compile("regex.replace_all", &pattern, &text)?;
    let text = text.to_str()?;
    let template = template.as_bytes();
    let pieces = parse_template(&re, &template)
        .map_err(|error| Error::runtime(format!("regex.replace_all: {error}")))?;
    let mut result = Vec::with_capacity(text.len());
    let mut add = |part: &[u8]| {
        if part.len() > MAX_RESULT_BYTES - result.len() {
            return Err(Error::runtime("regex.replace_all: result exceeds 16 MiB"));
        }
        result.extend_from_slice(part);
        Ok(())
    };
    let mut position = 0;
    let mut replace = |start: usize, end: usize, captures: Option<&Captures>| {
        InterruptHandle::check_active()?;
        add(&text.as_bytes()[position..start])?;
        position = end;
        for piece in &pieces {
            match piece {
                Piece::Text(part) => add(part)?,
                Piece::Group(0) => add(&text.as_bytes()[start..end])?,
                Piece::Group(index) => {
                    if let Some(group) = captures.and_then(|captures| captures.get(*index)) {
                        add(group.as_str().as_bytes())?;
                    }
                }
            }
        }
        Ok::<_, Error>(())
    };
    // Finding the groups costs more than finding the matches.
    if pieces
        .iter()
        .any(|piece| matches!(piece, Piece::Group(1..)))
    {
        for captures in re.captures_iter(&text) {
            let found = captures.get_match();
            replace(found.start(), found.end(), Some(&captures))?;
        }
    } else {
        for found in re.find_iter(&text) {
            replace(found.start(), found.end(), None)?;
        }
    }
    add(&text.as_bytes()[position..])?;
    InterruptHandle::check_active()?;
    lua.create_string(result)
}
