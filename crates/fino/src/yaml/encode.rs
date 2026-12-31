//! Write block-style YAML that `yaml.decode` and other parsers read alike.
//!
//! Parsers of YAML 1.1 and 1.2 disagree on the type of many plain scalars, so
//! text stays plain only where both read it as the same string.
use std::{collections::HashSet, ffi::c_void};

use mlua::{Error, Lua, LuaString, Table, Value};

use super::{MAX_BYTES, MAX_DEPTH, MAX_ENTRIES};
use crate::{
    InterruptHandle,
    data_tables::{Shape, ValuePath, shape},
    json::MAX_SAFE_INTEGER,
};

/// Parsers look for the `:` of a key without `?` within 1024 characters.
const MAX_SIMPLE_KEY: usize = 1000;

pub(super) fn document(
    lua: &Lua,
    value: Value,
    null: &Table,
    arrays: &Table,
) -> mlua::Result<LuaString> {
    InterruptHandle::check_active()?;
    let mut encoder = Encoder {
        output: String::new(),
        null,
        arrays,
        active: HashSet::new(),
        entries: 0,
        pending: 0,
    };
    encoder.value(value, Place::Root, 0, &ValuePath::Root("yaml.encode"))?;
    lua.create_string(encoder.output)
}

/// What stands before a value on its line.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// Nothing.
    Root,
    /// The `-` of a list, which a list or map can follow on the same line.
    Item,
    /// The `:` of a key.
    Entry,
}

struct Encoder<'a> {
    output: String,
    null: &'a Table,
    arrays: &'a Table,
    active: HashSet<*const c_void>,
    /// Lists, maps and keys, which `yaml.decode` limits.
    entries: usize,
    /// Bytes of the keys that are copied and not yet written.
    pending: usize,
}

impl Encoder<'_> {
    fn write(&mut self, text: &str) -> mlua::Result<()> {
        if text.len() > MAX_BYTES - self.output.len() {
            return Err(Error::runtime("yaml.encode: document exceeds 16 MiB"));
        }
        self.output.push_str(text);
        Ok(())
    }

    fn count(&mut self) -> mlua::Result<()> {
        self.entries += 1;
        if self.entries > MAX_ENTRIES {
            return Err(Error::runtime(format!(
                "yaml.encode: document has more than {MAX_ENTRIES} lists, maps and keys"
            )));
        }
        Ok(())
    }

    fn indent(&mut self, columns: usize) -> mlua::Result<()> {
        self.write(&" ".repeat(columns))
    }

    /// Write `text` after the marker of its `place`, and end the line.
    fn scalar(&mut self, text: &str, place: Place) -> mlua::Result<()> {
        if place != Place::Root {
            self.write(" ")?;
        }
        self.write(text)?;
        self.write("\n")
    }

    /// Write a value that follows its marker, up to the end of its last line.
    /// The lines of a list or map start at `indent`.
    fn value(
        &mut self,
        value: Value,
        place: Place,
        indent: usize,
        path: &ValuePath<'_>,
    ) -> mlua::Result<()> {
        InterruptHandle::check_active()?;
        match value {
            Value::Table(table) if table == *self.null => self.scalar("null", place),
            Value::Table(table) => self.table(&table, place, indent, path),
            Value::Boolean(value) => self.scalar(if value { "true" } else { "false" }, place),
            Value::Integer(value) => self.scalar(&number(value as f64), place),
            Value::Number(value) if value.is_finite() => self.scalar(&number(value), place),
            Value::Number(_) => Err(path.error("numbers must be finite")),
            Value::String(text) => {
                let text = self.text(&text, path, "text must be valid UTF-8")?;
                match block_header(&text) {
                    Some(header) => {
                        self.scalar(header, place)?;
                        // The text of a root value needs an indent too.
                        let indent = if place == Place::Root { 2 } else { indent };
                        for line in text.strip_suffix('\n').unwrap_or(&text).split('\n') {
                            if !line.is_empty() {
                                self.indent(indent)?;
                                self.write(line)?;
                            }
                            self.write("\n")?;
                        }
                        Ok(())
                    }
                    None if is_plain(&text) => self.scalar(&text, place),
                    None => self.scalar(&quoted(&text), place),
                }
            }
            value if value.is_null() => Err(path.error("cannot encode json.null, use yaml.null")),
            other => Err(path.error(&format!("cannot encode {}", other.type_name()))),
        }
    }

    /// Refuse text that cannot fit before it is copied.
    fn text(
        &self,
        text: &LuaString,
        path: &ValuePath<'_>,
        invalid_utf8: &str,
    ) -> mlua::Result<mlua::BorrowedStr> {
        if text.as_bytes().len() + self.pending > MAX_BYTES - self.output.len() {
            return Err(Error::runtime("yaml.encode: document exceeds 16 MiB"));
        }
        text.to_str().map_err(|_| path.error(invalid_utf8))
    }

    fn table(
        &mut self,
        table: &Table,
        place: Place,
        indent: usize,
        path: &ValuePath<'_>,
    ) -> mlua::Result<()> {
        if self.active.len() >= MAX_DEPTH {
            return Err(path.error("nesting exceeds 64 collections"));
        }
        let id = table.to_pointer();
        if !self.active.insert(id) {
            return Err(path.error("cyclic table"));
        }
        self.count()?;
        let marked: Option<bool> = self.arrays.raw_get(table)?;
        let shape = shape(table, marked.unwrap_or(false)).map_err(|error| match error {
            Error::RuntimeError(message) => path.error(&message),
            other => other,
        })?;
        match shape {
            Shape::Array(0) => self.scalar("[]", place)?,
            Shape::Array(len) => {
                for index in 1..=len {
                    self.start_line(index == 1, place, indent)?;
                    self.write("-")?;
                    self.value(
                        table.raw_get(index)?,
                        Place::Item,
                        indent + 2,
                        &ValuePath::Index(path, index),
                    )?;
                }
            }
            Shape::Object => {
                let keys = self.keys(table, path)?;
                if keys.is_empty() {
                    self.scalar("{}", place)?;
                }
                for (index, key) in keys.iter().enumerate() {
                    self.pending -= key.len();
                    let value = table.raw_get(key.as_str())?;
                    self.start_line(index == 0, place, indent)?;
                    self.key(key, indent)?;
                    self.value(value, Place::Entry, indent + 2, &ValuePath::Key(path, key))?;
                }
            }
        }
        self.active.remove(&id);
        Ok(())
    }

    /// The keys of a map in order. They are copied, because Lua's stack has
    /// room for about a million strings that Rust holds, and a map can have
    /// more keys. The limits of the document end the copying early.
    fn keys(&mut self, table: &Table, path: &ValuePath<'_>) -> mlua::Result<Vec<String>> {
        let mut keys = Vec::new();
        table.for_each::<LuaString, Value>(|key, _| {
            self.count()?;
            let key = self.text(&key, path, "table key must be valid UTF-8")?;
            self.pending += key.len();
            keys.push(key.to_owned());
            Ok(())
        })?;
        // Strings compare by their bytes.
        keys.sort_unstable();
        Ok(keys)
    }

    /// Start the line of a list item or map entry.
    fn start_line(&mut self, first: bool, place: Place, indent: usize) -> mlua::Result<()> {
        match place {
            Place::Root if first => Ok(()),
            Place::Item if first => self.write(" "),
            Place::Entry if first => {
                self.write("\n")?;
                self.indent(indent)
            }
            _ => self.indent(indent),
        }
    }

    fn key(&mut self, key: &str, indent: usize) -> mlua::Result<()> {
        let quoted = if is_plain(key) {
            None
        } else {
            Some(quoted(key))
        };
        let text = quoted.as_deref().unwrap_or(key);
        if text.len() > MAX_SIMPLE_KEY {
            self.write("? ")?;
            self.write(text)?;
            self.write("\n")?;
            self.indent(indent)?;
        } else {
            self.write(text)?;
        }
        self.write(":")
    }
}

/// A finite number. YAML 1.1 takes an exponent only after a fraction and with
/// a sign, and reads other forms as text.
fn number(value: f64) -> String {
    if value.fract() == 0.0
        && value.abs() <= MAX_SAFE_INTEGER as f64
        && (value != 0.0 || value.is_sign_positive())
    {
        return (value as i64).to_string();
    }
    let text = format!("{value:?}");
    let Some((digits, exponent)) = text.split_once('e') else {
        return text;
    };
    let fraction = if digits.contains('.') { "" } else { ".0" };
    let sign = if exponent.starts_with('-') { "" } else { "+" };
    format!("{digits}{fraction}e{sign}{exponent}")
}

/// Whether every parser reads `text` without quotes as this same string.
fn is_plain(text: &str) -> bool {
    let mut chars = text.chars();
    let starts_plain = match chars.next() {
        // `./build`, `../build` and `.github`, but not `.5` or `...`.
        Some('.') => {
            text.starts_with("../")
                || chars
                    .next()
                    .is_some_and(|next| next.is_alphabetic() || next == '/')
        }
        // A digit or sign can start a number, a date, a time or a list item.
        // The others here have a meaning at the start of a value.
        Some(first) => !first.is_ascii_digit() && !"+-?:,[]{}#&*!|>'\"%@`=<~ ".contains(first),
        None => false,
    };
    starts_plain
        && !text.ends_with([' ', ':'])
        && !text.contains(": ")
        && !text.contains(" #")
        && !text.chars().any(needs_escape)
        && !is_reserved(text)
}

/// Words that YAML 1.1 or 1.2 reads as a boolean, null or number.
fn is_reserved(text: &str) -> bool {
    const WORDS: [&str; 11] = [
        "true", "false", "null", "yes", "no", "on", "off", "y", "n", ".inf", ".nan",
    ];
    // Parsers of YAML 1.1 differ on where a number can have its point,
    // exponent and underscores. Some read `e07`, `.e5` or `.E+7` as one.
    let number = text.contains(|ch: char| ch.is_ascii_digit())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || b"+-._,eE".contains(&byte));
    number || WORDS.iter().any(|word| text.eq_ignore_ascii_case(word))
}

/// Characters that a document cannot hold as they are, and spaces and line
/// breaks that a reader would not see or a parser would change.
fn needs_escape(ch: char) -> bool {
    matches!(
        ch,
        '\0'..='\u{1f}' | '\u{7f}'..='\u{a0}' | '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}'
    )
}

/// The header of a literal block for `text`, or `None` where a block could not
/// hold it. A block needs a line break to be worth its lines, and its first
/// line sets the indent.
fn block_header(text: &str) -> Option<&'static str> {
    let content = text.trim_end_matches('\n');
    let first = content.trim_start_matches('\n').chars().next()?;
    if !text.contains('\n')
        || matches!(first, ' ' | '\t')
        || text
            .chars()
            .any(|ch| needs_escape(ch) && !matches!(ch, '\n' | '\t'))
    {
        return None;
    }
    Some(match text.len() - content.len() {
        0 => "|-",
        1 => "|",
        _ => "|+",
    })
}

fn quoted(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for ch in text.chars() {
        match ch {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            ch if needs_escape(ch) => quoted.push_str(&format!("\\u{:04X}", ch as u32)),
            ch => quoted.push(ch),
        }
    }
    quoted.push('"');
    quoted
}
