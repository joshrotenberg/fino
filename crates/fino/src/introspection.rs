//! Retain the Luau source that was used to create a function.
use full_moon::{ast::FunctionBody, node::Node, visitors::Visitor};
use mlua::{Error, Function, Lua, Table};

const SOURCES: &str = "fino::luau_sources";

pub(crate) fn remember(
    lua: &Lua,
    environment: &Table,
    chunk: &str,
    source: &str,
) -> mlua::Result<()> {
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
    let text = sources
        .raw_get::<Option<String>>(chunk)?
        .ok_or_else(unavailable)?;
    let mut finder = Definition { line, end: None };
    if let Ok(ast) = full_moon::parse_fallible(&text, full_moon::LuaVersion::luau()).into_result() {
        finder.visit_ast(&ast);
    }
    let source = text
        .lines()
        .skip(line - 1)
        .take(finder.end.unwrap_or(line) - line + 1)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(format!("{location}\n{source}"))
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
