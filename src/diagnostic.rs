//! Structured source information and terminal-independent diagnostic rendering.
use std::fmt;

use mlua::{Function, Lua, Table};
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug, PartialEq)]
pub struct SourceLocation {
    pub filename: String,
    pub line: usize,
    /// One-based Unicode character column, when the compiler/parser supplies it.
    /// Runtime frames usually identify a line only.
    pub column: Option<usize>,
    pub source_line: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StackFrame {
    pub location: SourceLocation,
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diagnostic {
    pub location: Option<SourceLocation>,
    pub frames: Vec<StackFrame>,
    pub notes: Vec<String>,
}

/// Script failures retain structured details through mlua's external error.
#[derive(Debug)]
pub struct DiagnosticError {
    pub kind: String,
    pub message: String,
    pub diagnostic: Diagnostic,
}

impl fmt::Display for DiagnosticError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.diagnostic.render(&self.kind, &self.message, false))
    }
}
impl std::error::Error for DiagnosticError {}

fn location(table: Table) -> mlua::Result<SourceLocation> {
    Ok(SourceLocation {
        filename: table.get("filename")?,
        line: table.get("line")?,
        column: table.get("column")?,
        source_line: table
            .get::<Option<mlua::LuaString>>("source_line")?
            .map(|s| s.to_string_lossy()),
    })
}

impl Diagnostic {
    pub(crate) fn from_table(table: &Table) -> mlua::Result<Self> {
        Ok(Self {
            location: table
                .get::<Option<Table>>("location")?
                .map(location)
                .transpose()?,
            frames: table
                .get::<Table>("frames")?
                .sequence_values::<Table>()
                .map(|frame| {
                    let frame = frame?;
                    Ok(StackFrame {
                        location: location(frame.get("location")?)?,
                        name: frame.get("name")?,
                    })
                })
                .collect::<mlua::Result<_>>()?,
            notes: table
                .get::<Table>("notes")?
                .sequence_values()
                .collect::<mlua::Result<_>>()?,
        })
    }

    pub fn render(&self, kind: &str, message: &str, color: bool) -> String {
        let red = if color { "\x1b[1;31m" } else { "" };
        let reset = if color { "\x1b[0m" } else { "" };
        let mut out = format!("{red}{kind} error{reset}: {message}");
        if let Some(loc) = &self.location {
            out.push_str(&format!("\n --> {}:{}", loc.filename, loc.line));
            if let Some(column) = loc.column {
                out.push_str(&format!(":{column}"));
            }
            if let Some(source) = &loc.source_line {
                let width = loc.line.to_string().len();
                out.push_str(&format!(
                    "\n{:width$} |\n{} | {}",
                    "",
                    loc.line,
                    expand(source)
                ));
                if let Some(column) = loc.column {
                    let prefix: String = source.chars().take(column.saturating_sub(1)).collect();
                    let offset = expand(&prefix).width();
                    out.push_str(&format!(
                        "\n{:width$} | {}{red}^{reset}",
                        "",
                        " ".repeat(offset)
                    ));
                }
            }
        }
        if !self.frames.is_empty() {
            out.push_str("\nStack trace:");
            for frame in &self.frames {
                let name = frame.name.as_deref().unwrap_or("<expression>");
                out.push_str(&format!(
                    "\n  {}:{} in {name}",
                    frame.location.filename, frame.location.line
                ));
            }
        }
        for note in &self.notes {
            out.push_str(&format!("\n  = {note}"));
        }
        out
    }
}

// Tabs use four-column stops. Escape controls in source excerpts so the gutter
// and caret describe what is actually displayed.
fn expand(source: &str) -> String {
    let mut result = String::new();
    for ch in source.chars() {
        if ch == '\t' {
            result.push_str(&" ".repeat(4 - result.width() % 4));
        } else if ch.is_control() {
            result.extend(ch.escape_default());
        } else {
            result.push(ch);
        }
    }
    result
}

/// Inspect only source/name/line information; no Lua debug library is exposed.
pub(crate) fn function_reader(lua: &Lua) -> mlua::Result<Function> {
    lua.create_function(|lua, function: Function| {
        let info = function.info();
        let result = lua.create_table()?;
        result.set("source", info.source)?;
        result.set("what", info.what)?;
        result.set("line", info.line_defined)?;
        result.set("last_line", info.last_line_defined)?;
        Ok(result)
    })
}

pub(crate) fn source_renderer(lua: &Lua) -> mlua::Result<Function> {
    lua.create_function(|_, line: mlua::LuaString| Ok(expand(&line.to_string_lossy())))
}

/// Inspect only source/name/line information; no Lua debug library is exposed.
pub(crate) fn stack_reader(lua: &Lua) -> mlua::Result<Function> {
    lua.create_function(|lua, ()| {
        let frames = lua.create_table()?;
        for level in 0..128 {
            let Some(frame) = lua.inspect_stack(level, |debug| {
                let source = debug.source();
                (
                    source.source.map(|s| s.into_owned()),
                    debug.current_line(),
                    debug.names().name.map(|s| s.into_owned()),
                    debug.function(),
                    source.short_src.map(|s| s.into_owned()),
                )
            }) else {
                break;
            };
            let entry = lua.create_table()?;
            entry.set("source", frame.0)?;
            entry.set("line", frame.1)?;
            entry.set("name", frame.2)?;
            entry.set("function", frame.3)?;
            entry.set("short_src", frame.4)?;
            frames.push(entry)?;
        }
        Ok(frames)
    })
}

/// Fennel's macro error handler expects debug.traceback. Supply just that
/// read-only operation in the compiler's private environment.
pub(crate) fn macro_traceback(lua: &Lua) -> mlua::Result<Function> {
    lua.create_function(|lua, (value, level): (mlua::Value, Option<usize>)| {
        let mut message = match value {
            mlua::Value::String(value) => value.to_string_lossy(),
            value => value
                .to_string()
                .unwrap_or_else(|_| "<unprintable macro error>".into()),
        };
        for index in 0..128 {
            let Some(source) = lua.inspect_stack(index, |debug| {
                debug.source().short_src.map(|s| s.into_owned())
            }) else {
                break;
            };
            if let Some(source) = source
                && let Some(rest) = message.strip_prefix(&format!("{source}:"))
                && let Some((line, body)) = rest.split_once(": ")
                && line.parse::<usize>().is_ok()
            {
                message = body.to_owned();
                break;
            }
        }
        lua.traceback(Some(&message), level.unwrap_or(1))
    })
}
