//! Decode one bounded configuration document directly from YAML parser events.
mod encode;
mod input;

use input::{LimitedInput, ReadAhead};
use mlua::{Error, Lua, Table, Value};
use saphyr_parser::{Event, Marker, Parser, ScalarStyle, Span};

use crate::{
    InterruptHandle,
    data_tables::{array_copy, array_marks},
    json::MAX_SAFE_INTEGER,
};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const TOO_MANY_ITEMS: &str = "list or map in brackets has too many items";
const MAX_ENTRIES: usize = 3_000_000;

pub(crate) fn module(lua: &Lua) -> mlua::Result<Table> {
    let null = match lua.named_registry_value::<Option<Table>>("fino::yaml_null")? {
        Some(null) => null,
        None => {
            let null = lua.create_table()?;
            null.raw_set("kind", "null")?;
            null.set_readonly(true);
            lua.set_named_registry_value("fino::yaml_null", &null)?;
            null
        }
    };
    let exports = lua.create_table()?;
    exports.raw_set("null", &null)?;
    let arrays = array_marks(lua, "fino::yaml_arrays")?;
    let marks = arrays.clone();
    exports.raw_set(
        "array",
        lua.create_function(move |lua, value| array_copy(lua, value, &marks, "yaml.array"))?,
    )?;
    let marks = arrays.clone();
    let nothing = null.clone();
    exports.raw_set(
        "encode",
        lua.create_function(move |lua, value| encode::document(lua, value, &nothing, &marks))?,
    )?;
    exports.raw_set(
        "decode",
        lua.create_function(move |lua, value| {
            InterruptHandle::check_active()?;
            let Value::String(text) = value else {
                return Err(Error::runtime("yaml.decode expects a string"));
            };
            let bytes = text.as_bytes();
            if bytes.len() > MAX_BYTES {
                return Err(Error::runtime("yaml.decode: document exceeds 16 MiB"));
            }
            let source = std::str::from_utf8(&bytes)
                .map_err(|_| Error::runtime("yaml.decode: document must be valid UTF-8"))?;
            let eof = validate_source(source)?;
            let read_ahead = ReadAhead::default();
            Decoder {
                lua,
                null: &null,
                arrays: &arrays,
                eof,
                parser: Parser::new(LimitedInput::new(source, &read_ahead)),
                read_ahead: &read_ahead,
                entries: 0,
            }
            .document()
        })?,
    )?;
    exports.set_readonly(true);
    Ok(exports)
}

// This configuration profile accepts YAML's printable source character set.
// Double-quoted escape sequences can still express control characters in values.
fn validate_source(source: &str) -> mlua::Result<Marker> {
    let mut line = 1;
    let mut col = 0;
    let mut count = 0;
    let mut after_cr = false;
    for ch in source.chars() {
        match ch {
            '\r' => {
                line += 1;
                col = 0;
            }
            '\n' => {
                if !after_cr {
                    line += 1;
                }
                col = 0;
            }
            '\t' | ' '..='~' | '\u{85}' | '\u{a0}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}' => {
                col += 1
            }
            _ => {
                return Err(located(
                    Marker::new(count, line, col),
                    "invalid literal source character",
                ));
            }
        }
        after_cr = ch == '\r';
        count += 1;
    }
    Ok(Marker::new(count, line, col))
}

fn located(at: Marker, message: &str) -> Error {
    Error::runtime(format!(
        "yaml.decode: line {}, column {}: {message}",
        at.line(),
        at.col() + 1
    ))
}

struct Decoder<'lua, 'input> {
    lua: &'lua Lua,
    null: &'lua Table,
    arrays: &'lua Table,
    parser: Parser<'input, LimitedInput<'input>>,
    read_ahead: &'input ReadAhead,
    entries: usize,
    eof: Marker,
}

impl<'input> Decoder<'_, 'input> {
    fn next(&mut self) -> mlua::Result<(Event<'input>, Span)> {
        InterruptHandle::check_active()?;
        self.read_ahead.reset();
        let next = self
            .parser
            .next()
            .ok_or_else(|| Error::runtime("yaml.decode: unexpected end of stream"))?;
        let limited = self.read_ahead.exceeded();
        match next {
            Ok((_, span)) if limited => Err(located(span.start, TOO_MANY_ITEMS)),
            Ok(next) => Ok(next),
            Err(error) => {
                let at = *error.marker();
                // The scanner can advance to a synthetic newline at EOF.
                let at = if (at.line(), at.col()) > (self.eof.line(), self.eof.col()) {
                    self.eof
                } else {
                    at
                };
                let message = if limited {
                    TOO_MANY_ITEMS
                } else {
                    error.info()
                };
                Err(located(at, message))
            }
        }
    }

    fn document(mut self) -> mlua::Result<Value> {
        self.next()?; // StreamStart
        let (start, span) = self.next()?;
        if !matches!(start, Event::DocumentStart(_)) {
            return Err(located(span.start, "expected one YAML document"));
        }
        let (event, span) = self.next()?;
        let root = self.node(event, span.start, 0)?;
        self.next()?; // DocumentEnd
        let (end, span) = self.next()?;
        if end != Event::StreamEnd {
            return Err(located(
                span.start,
                "multiple YAML documents are unsupported",
            ));
        }
        InterruptHandle::check_active()?;
        Ok(root)
    }

    /// Count a list, a map or a map key. Luau needs far more memory for these
    /// than for the scalars of a list.
    fn count(&mut self, at: Marker) -> mlua::Result<()> {
        self.entries += 1;
        if self.entries > MAX_ENTRIES {
            return Err(located(
                at,
                "document has more than 3000000 lists, maps and keys",
            ));
        }
        Ok(())
    }

    fn node(&mut self, event: Event<'input>, at: Marker, depth: usize) -> mlua::Result<Value> {
        if matches!(event, Event::SequenceStart(..) | Event::MappingStart(..)) {
            self.count(at)?;
        }
        match event {
            Event::Scalar(text, style, 0, None) => self.scalar(&text, style, at),
            Event::SequenceStart(0, None) | Event::MappingStart(0, None) if depth >= MAX_DEPTH => {
                Err(located(at, "nesting exceeds 64 collections"))
            }
            Event::SequenceStart(0, None) => {
                let array = self.lua.create_table()?;
                self.arrays.raw_set(&array, true)?;
                for index in 1.. {
                    let (event, span) = self.next()?;
                    if event == Event::SequenceEnd {
                        break;
                    }
                    array.raw_set(index, self.node(event, span.start, depth + 1)?)?;
                }
                Ok(Value::Table(array))
            }
            Event::MappingStart(0, None) => {
                let map = self.lua.create_table()?;
                loop {
                    let (event, span) = self.next()?;
                    if event == Event::MappingEnd {
                        break;
                    }
                    let Event::Scalar(key, _, 0, None) = event else {
                        return Err(located(
                            span.start,
                            "mapping keys must be untagged scalar text without anchors",
                        ));
                    };
                    self.count(span.start)?;
                    if map.raw_get::<Value>(key.as_ref())? != Value::Nil {
                        return Err(located(span.start, "duplicate mapping key"));
                    }
                    let (event, span) = self.next()?;
                    map.raw_set(key.as_ref(), self.node(event, span.start, depth + 1)?)?;
                }
                Ok(Value::Table(map))
            }
            _ => Err(located(
                at,
                "anchors, aliases and explicit tags are unsupported",
            )),
        }
    }

    fn scalar(&self, text: &str, style: ScalarStyle, at: Marker) -> mlua::Result<Value> {
        if style == ScalarStyle::Plain {
            match text {
                "" | "~" | "null" | "Null" | "NULL" => return Ok(Value::Table(self.null.clone())),
                "true" | "True" | "TRUE" => return Ok(Value::Boolean(true)),
                "false" | "False" | "FALSE" => return Ok(Value::Boolean(false)),
                _ => {}
            }
            if let Some((digits, radix)) = integer_digits(text) {
                let n = i64::from_str_radix(digits, radix)
                    .ok()
                    .filter(|n| (-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(n))
                    .ok_or_else(|| located(at, "integer exceeds the safe Luau range"))?;
                return Ok(Value::Number(n as f64));
            }
            if matches!(
                text.strip_prefix(['+', '-']).unwrap_or(text),
                ".inf" | ".Inf" | ".INF" | ".nan" | ".NaN" | ".NAN"
            ) {
                return Err(located(at, "non-finite number"));
            }
            if text
                .bytes()
                .all(|b| b.is_ascii_digit() || b".eE+-".contains(&b))
                && let Ok(number) = text.parse::<f64>()
            {
                if !number.is_finite() {
                    return Err(located(at, "non-finite number"));
                }
                return Ok(Value::Number(number));
            }
        }
        self.lua.create_string(text).map(Value::String)
    }
}

fn integer_digits(text: &str) -> Option<(&str, u32)> {
    if let Some(hex) = text.strip_prefix("0x") {
        return (!hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .then_some((hex, 16));
    }
    if let Some(octal) = text.strip_prefix("0o") {
        return (!octal.is_empty() && octal.bytes().all(|b| matches!(b, b'0'..=b'7')))
            .then_some((octal, 8));
    }
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some((text, 10))
}
