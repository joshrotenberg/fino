//! Retain the source that was used to create a function.
use full_moon::{ast::FunctionBody, node::Node, visitors::Visitor};
use mlua::{Error, Function, IntoLua, Lua, Table, Value};

const SOURCES: &str = "fino::luau_sources";

pub(crate) fn remember(
    lua: &Lua,
    environment: &Table,
    chunk: &str,
    source: &str,
) -> mlua::Result<()> {
    record(lua, environment, chunk, source)
}

/// Note that a chunk was loaded from bytecode that came without its source, so
/// that a lookup can say why there is none.
pub(crate) fn remember_bytecode(lua: &Lua, environment: &Table, chunk: &str) -> mlua::Result<()> {
    record(lua, environment, chunk, false)
}

fn record(lua: &Lua, environment: &Table, chunk: &str, source: impl IntoLua) -> mlua::Result<()> {
    let registry = match lua.named_registry_value::<Option<Table>>(SOURCES)? {
        Some(table) => table,
        None => {
            let table = lua.create_table()?;
            table.set_metatable(Some(lua.create_table_from([("__mode", "k")])?))?;
            lua.set_named_registry_value(SOURCES, &table)?;
            table
        }
    };
    let sources = match registry.raw_get::<Option<Table>>(environment)? {
        Some(sources) => sources,
        None => {
            let sources = lua.create_table()?;
            registry.raw_set(environment, &sources)?;
            sources
        }
    };
    sources.raw_set(chunk, source)
}

pub(crate) fn describe(
    lua: &Lua,
    function: &Function,
    name: &str,
    source: bool,
) -> mlua::Result<String> {
    let info = function.info();
    let unavailable = || Error::runtime(format!("no Luau source for '{name}'"));
    let chunk = info.source.as_deref().ok_or_else(unavailable)?;
    let line = info
        .line_defined
        .filter(|&line| line > 0)
        .ok_or_else(unavailable)?;
    let label = chunk.strip_prefix(['@', '=']).unwrap_or(chunk);
    let location = format!("{label}:{line}");
    if !source {
        let vararg = if info.is_vararg { ", variadic" } else { "" };
        let count = info.num_params;
        let label = if count == 1 {
            "parameter"
        } else {
            "parameters"
        };
        return Ok(format!("{name} ({count} {label}{vararg})\n{location}"));
    }
    // Two bundles can use the same relative chunk name in one VM.
    let environment = function.environment().ok_or_else(unavailable)?;
    let registry = lua
        .named_registry_value::<Option<Table>>(SOURCES)?
        .ok_or_else(unavailable)?;
    let sources = registry
        .raw_get::<Option<Table>>(environment)?
        .ok_or_else(unavailable)?;
    let text = match sources.raw_get::<Value>(chunk)? {
        Value::String(text) => text.to_str()?.to_string(),
        Value::Boolean(false) => {
            return Err(Error::runtime(format!(
                "no Luau source for '{name}' ({location}): a --bytecode build leaves it out. \
                 Build without --bytecode to keep it."
            )));
        }
        _ => return Err(unavailable()),
    };
    let end = if label.ends_with(".taro") {
        form_end(&text, line)
    } else {
        let mut finder = Definition { line, end: None };
        let ast = full_moon::parse_fallible(&text, full_moon::LuaVersion::luau()).into_result();
        if let Ok(ast) = ast {
            finder.visit_ast(&ast);
        }
        finder.end
    };
    let source = text
        .lines()
        .skip(line - 1)
        .take(end.unwrap_or(line) - line + 1)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(format!("{location}\n{source}"))
}

/// The line where the first form on a line of a Taro file ends.
fn form_end(text: &str, line: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (number, line) in text.lines().enumerate().skip(line - 1) {
        let mut characters = line.chars();
        while let Some(character) = characters.next() {
            match character {
                ';' => break,
                '\\' => _ = characters.next(),
                '"' => {
                    // A string cannot span lines.
                    while let Some(character) = characters.next() {
                        match character {
                            '"' => break,
                            '\\' => _ = characters.next(),
                            _ => {}
                        }
                    }
                }
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(number + 1);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

struct Definition {
    line: usize,
    end: Option<usize>,
}

impl Visitor for Definition {
    fn visit_function_body(&mut self, body: &FunctionBody) {
        if body
            .start_position()
            .is_some_and(|pos| pos.line() == self.line)
            && let Some(end) = body.end_position()
        {
            self.end = Some(
                self.end
                    .map_or(end.line(), |previous| previous.max(end.line())),
            );
        }
    }
}
