//! Shallow inspection and dotted member lookup in the running VM.
use std::collections::HashSet;

use mlua::Value;

use super::Repl;
use crate::{compiler, compiler::prompt, frontend::Reader};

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
            && compiler::name(&text)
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

/// Use the Fino reader to keep comments, strings, and incomplete forms from
/// exposing a suffix that only looks like a dotted name.
fn dotted_token(line: &str, cursor: usize) -> Option<(usize, &str, &str)> {
    let mut reader = Reader {
        source: line,
        pos: 0,
    };
    while reader.pos < cursor {
        let token = reader.token().ok()?;
        if reader.pos == cursor {
            let (path, prefix) = token.raw.rsplit_once('.')?;
            if path.split('.').all(compiler::name) && (prefix.is_empty() || compiler::name(prefix))
            {
                return Some((token.start, path, prefix));
            }
        }
    }
    None
}

impl Repl {
    /// Complete the dotted name ending at the byte offset `cursor`. The first
    /// result is the byte offset to replace, the second is the list of complete
    /// names, sorted for display. Strings and comments have no completions.
    ///
    /// Roots are live prompt bindings, exports, or builtin names. Only
    /// directly stored table members with valid Fino names are suggested.
    /// Completion does not evaluate forms or invoke user metamethods.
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
                && compiler::name(&key)
            {
                candidates.push(format!("{path}.{key}"));
            }
            Ok(())
        })?;
        candidates.sort_unstable();
        Ok((start, candidates))
    }

    fn root_value(&self, name: &str) -> mlua::Result<Value> {
        // A session definition shadows an export even if its value is nil.
        if prompt::CONTEXT_NAMES.contains(&name) || self.definitions.contains(name) {
            return self.bindings.raw_get(name);
        }
        if !compiler::valid_binding(name) {
            return Ok(Value::Nil);
        }
        let export: Value = self.exports.raw_get(name)?;
        if !export.is_nil() || !compiler::builtin(name) {
            return Ok(export);
        }
        // Source and bundle environments inherit globals through a table.
        // Hosts may provide a custom chain, including a cycle or a getter.
        let mut env = self.environment.clone();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ReplInput;
    use mlua::{Lua, Table};

    fn session(lua: &Lua, row: &Table, exports: &Table) -> mlua::Result<Repl> {
        let env = lua.create_table()?;
        let meta = lua.create_table()?;
        meta.raw_set("__index", lua.globals())?;
        env.set_metatable(Some(meta))?;
        Repl::in_environment(
            lua,
            env,
            exports.clone(),
            Value::Table(row.clone()),
            lua.create_table()?,
            lua.create_table()?,
        )
    }

    #[test]
    fn inspection_evaluates_once_and_displays_raw_members_without_recursing() -> mlua::Result<()> {
        let lua = Lua::new();
        let row = lua.create_table()?;
        row.raw_set("self", &row)?;
        row.raw_set("odd.key", "line\nbreak")?;
        row.raw_set("run", lua.create_function(|_, ()| Ok(()))?)?;
        row.raw_set(1, true)?;
        let meta: Table = lua
            .load("return { __tostring = error, __index = error, __iter = error }")
            .eval()?;
        row.set_metatable(Some(meta))?;
        let exports = lua.create_table()?;
        let mut repl = session(&lua, &row, &exports)?;
        let result = repl.eval(
            "(i (do (set! workspace.count (+ (or (rawget workspace \"count\") 0) 1)) workspace))",
        )?;
        let ReplInput::Display(output) = result else {
            panic!("expected inspection")
        };
        assert_eq!(
            output,
            "table\n  [\"odd.key\"] = \"line\\nbreak\"\n  [1] = true\n  count = 1\n  run = #<function>\n  self = #<table>"
        );
        assert_eq!(row.raw_get::<i32>("count")?, 1);
        assert!(repl.eval("(i workspace workspace)").is_err());
        exports.raw_set("i", lua.create_function(|_, x: u32| Ok(x + 1))?)?;
        assert!(matches!(repl.eval("(i 5)")?, ReplInput::Values(v) if v[0] == Value::Integer(6)));
        repl.eval("(def i (fn [x] (+ x 2)))")?;
        assert!(matches!(repl.eval("(i 5)")?, ReplInput::Values(v) if v[0] == Value::Integer(7)));
        Ok(())
    }

    #[test]
    fn completion_reads_live_fields_and_respects_prompt_binding_precedence() -> mlua::Result<()> {
        let lua = Lua::new();
        let row = lua.create_table()?;
        let child = lua.create_table()?;
        child.raw_set("ready?", false)?;
        row.raw_set("apply!", lua.create_function(|_, ()| Ok(()))?)?;
        row.raw_set("child", &child)?;
        row.raw_set("missing.dot", &child)?;
        row.raw_set("bad\nkey", &child)?;
        row.raw_set(1, "ignored")?;
        row.raw_set(lua.create_string([0xff])?, "ignored")?;
        row.set_metatable(Some(
            lua.load("return {__index = error, __iter = error}")
                .eval()?,
        ))?;
        let exports = lua.create_table()?;
        exports.raw_set("alias", &child)?;
        exports.raw_set("nil", &child)?;
        let mut repl = session(&lua, &row, &exports)?;
        let candidates = |repl: &Repl, s: &str| repl.complete(s, s.len()).map(|(_, names)| names);
        assert_eq!(
            candidates(&repl, "workspace.")?,
            ["workspace.apply!", "workspace.child"]
        );
        assert_eq!(
            candidates(&repl, "workspace.child.r")?,
            ["workspace.child.ready?"]
        );
        assert_eq!(candidates(&repl, "alias.")?, ["alias.ready?"]);
        assert!(candidates(&repl, "nil.")?.is_empty());
        assert_eq!(candidates(&repl, "module.nil.")?, ["module.nil.ready?"]);
        repl.eval("(def alias workspace)")?;
        repl.eval("(set! workspace.my-field 42)")?;
        repl.eval("(set! workspace.child nil)")?;
        assert_eq!(
            candidates(&repl, "alias.")?,
            ["alias.apply!", "alias.my-field"]
        );
        repl.eval("(def alias nil)")?;
        assert!(candidates(&repl, "alias.")?.is_empty());
        assert_eq!(candidates(&repl, "module.alias.")?, ["module.alias.ready?"]);
        assert!(candidates(&repl, "workspace.missing.")?.is_empty());
        assert!(candidates(&repl, "workspace..")?.is_empty());
        assert!(candidates(&repl, "math.si")?.contains(&"math.sin".to_owned()));
        let line = "(do \"☕\" ; workspace.\n workspace.my)";
        let cursor = line.len() - 1;
        assert_eq!(
            repl.complete(line, cursor)?,
            (
                line.rfind("workspace").unwrap(),
                vec!["workspace.my-field".into()]
            )
        );
        for s in [
            "(i \"workspace.",
            "; workspace.",
            "(do :workspace.",
            "(unknown).",
            "workspace.42",
        ] {
            assert!(candidates(&repl, s)?.is_empty(), "{s}");
        }
        assert!(repl.complete("☕", 1)?.1.is_empty());
        Ok(())
    }
}
