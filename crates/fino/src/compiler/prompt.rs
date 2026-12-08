//! Compile a prompt with the same reader and emitter as a source file.
//! Session bindings and bare exports are live table lookups in the prompt's
//! private environment. Local Fino bindings still shadow them normally.
use super::{Emitter, Form, ReadError, Reader, ReloadTarget, Result, valid_binding};

pub(crate) const SESSION: &str = "__fino_session";
pub(crate) const EXPORTS: &str = "__fino_exports";
pub(crate) const CONTEXT_NAMES: [&str; 4] = ["workspace", "module", "ctx", "argv"];

// A qualified Luau type needs an identifier to the left of the dot. Bare
// prompt values instead address a live table slot, so give slots used as
// type namespaces a local alias at the beginning of this submission.
#[derive(Default)]
pub(super) struct TypeNamespaces(std::collections::BTreeMap<String, (String, bool)>);

impl TypeNamespaces {
    pub(super) fn identifier<'a>(&'a mut self, binding: &'a str) -> &'a str {
        match self.0.get_mut(binding) {
            Some((name, used)) => {
                *used = true;
                name
            }
            None => binding,
        }
    }
}

pub(crate) enum Action {
    Evaluate,
    Inspect,
    Define(String),
    Describe(crate::introspection::Detail, String),
}

pub(crate) enum Input {
    Empty,
    Incomplete,
    Reload(ReloadTarget),
    Expression {
        code: String,
        definitions: Vec<crate::frontend::Definition>,
        action: Action,
    },
}

pub(crate) fn compile<'a>(
    source: &str,
    definitions: impl Iterator<Item = &'a str>,
    exports: impl Iterator<Item = &'a str>,
) -> Result<Input> {
    let mut reader = Reader { source, pos: 0 };
    reader.skip_trivia();
    if reader.pos == source.len() {
        return Ok(Input::Empty);
    }
    let form = match Form::read(&mut reader, 0) {
        Ok(form) => form,
        Err(ReadError::Incomplete(_)) => return Ok(Input::Incomplete),
        Err(ReadError::Invalid(error)) => return Err(error),
    };
    reader.skip_trivia();
    if reader.pos != source.len() {
        return Err(reader.error(reader.pos, "enter one form at a time"));
    }
    if form.is_call("reload") {
        if let [_, target] = form.children.as_slice() {
            if let Some(method) = target.raw().strip_prefix("workspace.")
                && valid_binding(method)
            {
                return Ok(Input::Reload(ReloadTarget::WorkspaceMethod(
                    method.to_owned(),
                )));
            }
            let name = target.raw().strip_prefix("module.").unwrap_or(target.raw());
            if valid_binding(name) {
                return Ok(Input::Reload(ReloadTarget::Export(name.to_owned())));
            }
        }
        return Err(reader.error(
            form.origin.start,
            "expected (reload EXPORT) or (reload workspace.METHOD)",
        ));
    }
    let mut emitter = Emitter::new(reader);
    let mut generated = std::mem::take(&mut emitter.out);
    emitter
        .used
        .extend([EXPORTS.to_owned(), SESSION.to_owned()]);
    // Session definitions take precedence over bare module exports.
    let aliases = exports.map(|name| (EXPORTS, name)).chain(
        CONTEXT_NAMES
            .into_iter()
            .chain(definitions)
            .map(|name| (SESSION, name)),
    );
    for (index, (table, name)) in aliases.enumerate() {
        if valid_binding(name) {
            let slot = format!("{table}[\"{name}\"]");
            let namespace = emitter.fresh(format!("__fino_type_{index}"));
            emitter
                .prompt_types
                .0
                .insert(slot.clone(), (namespace, false));
            emitter.locals.push((name.to_owned(), slot));
        }
    }
    let reader = &emitter.reader;
    let (expr, action) = if form.is_call("def") {
        let [_, name, value] = form.children.as_slice() else {
            return Err(reader.error(form.origin.start, "expected (def NAME VALUE)"));
        };
        if !valid_binding(name.raw()) || CONTEXT_NAMES.contains(&name.raw()) {
            return Err(reader.error(
                name.origin.start,
                "expected a new or user-defined binding name",
            ));
        }
        (value, Action::Define(name.raw.clone()))
    } else if form.is_call("i") && emitter.resolve("i").is_none() {
        let [_, target] = form.children.as_slice() else {
            return Err(reader.error(form.origin.start, "expected (i EXPR)"));
        };
        (target, Action::Inspect)
    } else if (form.is_call("h") || form.is_call("s"))
        && emitter.resolve(form.children[0].raw()).is_none()
    {
        use crate::introspection::Detail;
        let head = &form.children[0];
        let [_, target] = form.children.as_slice() else {
            return Err(reader.error(
                form.origin.start,
                &format!("expected ({} NAME)", head.raw()),
            ));
        };
        if !target.raw().split('.').all(super::name) {
            return Err(reader.error(
                target.origin.start,
                "expected a function name or dotted path",
            ));
        }
        let detail = if head.raw() == "h" {
            Detail::Help
        } else {
            Detail::Source
        };
        (target, Action::Describe(detail, target.raw.clone()))
    } else {
        (&form, Action::Evaluate)
    };

    emitter.statement(expr, true)?;
    for (slot, (name, used)) in emitter.prompt_types.0 {
        if used {
            generated.push(&format!("local {name} = {slot}\n"), None);
        }
    }
    generated.append(emitter.out);
    Ok(Input::Expression {
        code: generated.text,
        definitions: generated.definitions,
        action,
    })
}

#[cfg(test)]
mod tests {
    use crate::{Repl, ReplInput};
    use mlua::{Lua, Value};

    #[test]
    fn inspect_commands_yield_to_exported_and_session_functions() -> mlua::Result<()> {
        let lua = Lua::new();
        let exports = lua.create_table()?;
        let mut repl = Repl::in_environment(
            &lua,
            lua.globals(),
            exports.clone(),
            Value::Nil,
            lua.create_table()?,
            lua.create_table()?,
        )?;
        repl.eval("(def identity (fn [x] x))")?;
        assert!(matches!(repl.eval("(h identity)")?, ReplInput::Display(_)));
        assert!(matches!(repl.eval("(s identity)")?, ReplInput::Display(_)));

        exports.raw_set("s", lua.create_function(|_, x: i32| Ok(x * 2))?)?;
        let ReplInput::Values(result) = repl.eval("(s 7)")? else {
            panic!("expected exported s")
        };
        assert_eq!(result[0], Value::Integer(14));

        repl.eval("(def h (fn [x] (+ x 1)))")?;
        repl.eval("(def s h)")?;
        for call in ["(h 2)", "(s 2)", "(let [h (fn [] 3)] (h))"] {
            let ReplInput::Values(result) = repl.eval(call)? else {
                panic!("expected ordinary call: {call}")
            };
            assert_eq!(result[0], Value::Integer(3));
        }
        Ok(())
    }
}
