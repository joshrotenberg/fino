mod inspect;

use full_moon::{
    LuaVersion,
    tokenizer::{Lexer, LexerResult, TokenizerErrorType},
};
use mlua::{Error, Function, Lua, MultiValue, Table, Value, chunk::ChunkMode};
use std::path::Path;

use crate::{
    introspection,
    modules::{self, SourceFiles},
    scoped_call,
};

const COMMAND_HELP: &str = "\
:help          List REPL commands.
:help EXPR     Show a Luau function's parameter count and source location.
:source EXPR   Show a Luau function's source.
:inspect EXPR  Show a value or list a table's fields.
Ctrl-D         Exit from an empty prompt.";

/// A Luau prompt attached to a running module in its host's VM.
pub struct Repl {
    lua: Lua,
    exports: Table,
    parent: Table,
    environment: Table,
    revision: usize,
}

pub enum ReplInput {
    Incomplete,
    Display(String),
    Values(MultiValue),
}

impl Repl {
    /// Attach to a loaded module, keeping the runtime values by reference.
    pub fn new(
        lua: &Lua,
        entry: &Path,
        exports: Table,
        workspace: Value,
        ctx: Table,
        argv: Table,
    ) -> mlua::Result<Self> {
        let entry = entry.canonicalize()?;
        let environment = modules::environment(lua, &entry, &SourceFiles::for_vm(lua, &entry)?)?;
        Self::in_environment(lua, environment, exports, workspace, ctx, argv)
    }

    /// Attach a prompt to a module in an application-supplied environment.
    pub fn in_environment(
        lua: &Lua,
        parent: Table,
        exports: Table,
        workspace: Value,
        ctx: Table,
        argv: Table,
    ) -> mlua::Result<Self> {
        let environment = lua.create_table()?;
        environment.raw_set("workspace", workspace)?;
        environment.raw_set("module", &exports)?;
        environment.raw_set("ctx", ctx)?;
        environment.raw_set("argv", argv)?;
        let meta = lua.create_table()?;
        let base = parent.clone();
        let module = exports.clone();
        meta.raw_set(
            "__index",
            lua.create_function(move |_, (_, key): (Table, Value)| {
                let value: Value = module.raw_get(&key)?;
                if value.is_nil() {
                    base.get(key)
                } else {
                    Ok(value)
                }
            })?,
        )?;
        environment.set_metatable(Some(meta))?;
        Ok(Self {
            lua: lua.clone(),
            exports,
            parent,
            environment,
            revision: 0,
        })
    }

    /// Evaluate a Luau expression or statement and retain session globals.
    pub fn eval(&mut self, source: &str) -> mlua::Result<ReplInput> {
        let trimmed = source.trim();
        if trimmed.is_empty() {
            return Ok(ReplInput::Values(MultiValue::new()));
        }
        self.revision += 1;
        if trimmed == ":help" {
            return Ok(ReplInput::Display(COMMAND_HELP.to_owned()));
        }
        let name = format!("=Fino REPL #{}", self.revision);
        if let Some(command) = trimmed.strip_prefix(':') {
            let (command, expression) = command
                .split_once(char::is_whitespace)
                .unwrap_or((command, ""));
            let expression = expression.trim();
            if !matches!(command, "inspect" | "help" | "source") {
                return Err(Error::runtime(format!("unknown REPL command :{command}")));
            }
            if expression.is_empty() {
                return Err(Error::runtime(format!(
                    ":{command} expects a Luau expression"
                )));
            }
            let function = self.compile(&format!("return {expression}"), &name)?;
            let value: Value = scoped_call::call(&self.lua, &function, ())?;
            let result = match (command, value) {
                ("inspect", value) => inspect::inspect(&value)?,
                (_, Value::Function(function)) => {
                    introspection::describe(&self.lua, &function, expression, command == "source")?
                }
                (_, value) => {
                    return Err(Error::runtime(format!(
                        "'{expression}' is a {}, expected a function",
                        value.type_name()
                    )));
                }
            };
            return Ok(ReplInput::Display(result));
        }

        let expression = format!("return {source}");
        let (function, text) = match self.compile(&expression, &name) {
            Ok(function) => (function, expression.as_str()),
            Err(expr_error) => match self.compile(source, &name) {
                Ok(function) => (function, source),
                Err(stmt_error)
                    if incomplete(&expr_error)
                        || incomplete(&stmt_error)
                        || unclosed_long_bracket(source) =>
                {
                    return Ok(ReplInput::Incomplete);
                }
                Err(stmt_error) => return Err(stmt_error),
            },
        };
        if text.contains("function") {
            introspection::remember(&self.lua, &self.environment, &name, text)?;
        }
        scoped_call::call(&self.lua, &function, ()).map(ReplInput::Values)
    }

    fn compile(&self, source: &str, name: &str) -> mlua::Result<Function> {
        self.lua
            .load(source)
            .set_name(name)
            .set_mode(ChunkMode::Text)
            .set_environment(self.environment.clone())
            .into_function()
    }
}

fn incomplete(error: &Error) -> bool {
    matches!(
        error,
        Error::SyntaxError {
            incomplete_input: true,
            ..
        }
    )
}

// Luau's compiler reports long-bracket strings and comments as syntax
// errors until the closing delimiter arrives, without the EOF flag.
fn unclosed_long_bracket(source: &str) -> bool {
    let LexerResult::Recovered(_, errors) = Lexer::new(source, LuaVersion::luau()).collect() else {
        return false;
    };
    errors.iter().any(|error| match error.error() {
        TokenizerErrorType::UnclosedComment => true,
        TokenizerErrorType::UnclosedString => source[error.position().bytes()..].starts_with('['),
        _ => false,
    })
}
