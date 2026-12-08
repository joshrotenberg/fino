//! Compile a prompt with the same reader and emitter as a source file.
//! Session bindings and bare exports are live table lookups in the prompt's
//! private environment. Local Fino bindings still shadow them normally.
use super::{Emitter, Form, ReadError, Reader, Result, valid_binding};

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

pub(crate) enum Input {
    Empty,
    Incomplete,
    Reload(String),
    Expression {
        code: String,
        define: Option<String>,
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
            let name = target.raw().strip_prefix("module.").unwrap_or(target.raw());
            if valid_binding(name) {
                return Ok(Input::Reload(name.to_owned()));
            }
        }
        return Err(reader.error(form.origin.start, "expected (reload EXPORT)"));
    }
    let (expr, define) = if form.is_call("def") {
        let [_, name, value] = form.children.as_slice() else {
            return Err(reader.error(form.origin.start, "expected (def NAME VALUE)"));
        };
        if !valid_binding(name.raw()) || CONTEXT_NAMES.contains(&name.raw()) {
            return Err(reader.error(
                name.origin.start,
                "expected a new or user-defined binding name",
            ));
        }
        (value, Some(name.raw.clone()))
    } else {
        (&form, None)
    };

    let mut emitter = Emitter::new(reader);
    let mut code = std::mem::take(&mut emitter.out.text);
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
    emitter.statement(expr, true)?;
    for (slot, (name, used)) in emitter.prompt_types.0 {
        if used {
            code.push_str(&format!("local {name} = {slot}\n"));
        }
    }
    code.push_str(&emitter.out.text);
    Ok(Input::Expression { code, define })
}
