//! Keep authored definitions and runtime source lines with the VM. A closure's
//! immutable debug source identifies its revision even if the source changes.
use std::{collections::HashMap, sync::Arc};

use crate::frontend::Definition;
use mlua::{AnyUserData, Error, Function, Lua};

const REGISTRY: &str = "fino::definition_origins";
// Leave room in Luau's 256-byte debug source buffer.
const MAX_DEBUG_NAME: usize = 240;

#[derive(Eq, Hash, PartialEq)]
struct Origins {
    label: String,
    chunk_name: String,
    definitions: Vec<Definition>,
    runtime_lines: Vec<usize>,
}

#[derive(Default)]
struct Catalog {
    names: HashMap<Arc<Origins>, String>,
    sources: Vec<(String, Arc<Origins>)>,
}

/// Return the debug name to pass to Luau when loading this chunk.
pub(crate) fn register(
    lua: &Lua,
    label: &str,
    chunk_name: String,
    definitions: &[Definition],
    runtime_lines: Vec<usize>,
) -> mlua::Result<String> {
    if definitions.is_empty() && runtime_lines.is_empty() {
        return Ok(chunk_name);
    }
    let catalog = match lua.named_registry_value::<Option<AnyUserData>>(REGISTRY)? {
        Some(catalog) => catalog,
        None => {
            let catalog = lua.create_any_userdata(Catalog::default())?;
            lua.set_named_registry_value(REGISTRY, &catalog)?;
            catalog
        }
    };
    let origins = Origins {
        label: label.to_owned(),
        chunk_name,
        definitions: definitions.to_vec(),
        runtime_lines,
    };
    let mut catalog = catalog.borrow_mut::<Catalog>()?;
    if let Some(name) = catalog.names.get(&origins) {
        return Ok(name.clone());
    }
    let mut name = format!("=[fino {}]", catalog.sources.len() + 1);
    let readable = origins.chunk_name.trim_start_matches('=');
    // Keep the readable name in raw VM errors when it fits in Luau's
    // source buffer. A long path can still be recovered from the short tag.
    if name.len() + 1 + readable.len() < MAX_DEBUG_NAME && !readable.contains('\n') {
        name.push(' ');
        name.push_str(readable);
    }
    let origins = Arc::new(origins);
    catalog.names.insert(origins.clone(), name.clone());
    catalog.sources.push((name.clone(), origins));
    Ok(name)
}

/// Remap Fino locations in an error returned by a call in this VM. The error
/// variants and typed Rust callback causes remain available to the host.
pub fn remap_runtime_error(lua: &Lua, mut error: Error) -> Error {
    let Ok(Some(catalog)) = lua.named_registry_value::<Option<AnyUserData>>(REGISTRY) else {
        return error;
    };
    let Ok(catalog) = catalog.borrow::<Catalog>() else {
        return error;
    };
    catalog.remap_error(&mut error);
    error
}

impl Catalog {
    fn source<'a>(&self, text: &'a str) -> Option<(&Origins, &'a str)> {
        let (id, _) = text.strip_prefix("[fino ")?.split_once(']')?;
        let index = id.parse::<usize>().ok()?.checked_sub(1)?;
        let (name, origins) = self.sources.get(index)?;
        let tail = text.strip_prefix(name.strip_prefix('=')?)?;
        Some((origins, tail))
    }

    fn remap_error(&self, error: &mut Error) {
        match error {
            Error::RuntimeError(text) => {
                let (message, traceback) = text
                    .rsplit_once("\nstack traceback:\n")
                    .map_or((text.as_str(), None), |(message, trace)| {
                        (message, Some(trace))
                    });
                let mut rendered = self.message(message, traceback);
                if let Some(traceback) = traceback {
                    rendered.push_str("\nstack traceback:\n");
                    rendered.push_str(&self.traceback(traceback));
                }
                *text = rendered;
            }
            Error::SyntaxError { message, .. } => *message = self.message(message, None),
            Error::CallbackError { traceback, cause } => {
                *traceback = self.traceback(traceback);
                self.remap_error(Arc::make_mut(cause));
            }
            Error::WithContext { cause, .. } | Error::BadArgument { cause, .. } => {
                self.remap_error(Arc::make_mut(cause));
            }
            _ => {}
        }
    }

    fn message(&self, mut text: &str, traceback: Option<&str>) -> String {
        let mut rendered = String::with_capacity(text.len());
        // A handwritten wrapper can prepend its own location to a Fino
        // error. Treat it as a location only if the VM also reports its frame.
        if let Some((prefix, rest)) = text.split_once(": ")
            && self.location(rest, false).is_some()
            && self.location(text, false).is_none()
            && traceback.is_some_and(|trace| {
                trace.lines().any(|frame| {
                    frame
                        .strip_prefix('\t')
                        .and_then(|frame| frame.strip_prefix(prefix))
                        .is_some_and(|suffix| suffix.starts_with(": in "))
                })
            })
        {
            rendered.push_str(prefix);
            rendered.push_str(": ");
            text = rest;
        }
        while let Some((location, rest)) = self.location(text, false) {
            rendered.push_str(&location);
            text = rest;
            if let Some(rest) = text.strip_prefix(": ") {
                rendered.push_str(": ");
                text = rest;
            } else {
                break;
            }
        }
        rendered.push_str(text);
        rendered
    }

    fn traceback(&self, traceback: &str) -> String {
        let mut rendered = String::with_capacity(traceback.len());
        for line in traceback.split_inclusive('\n') {
            if let Some((location, rest)) = line
                .strip_prefix('\t')
                .and_then(|frame| self.location(frame, false))
            {
                rendered.push('\t');
                rendered.push_str(&location);
                if let Some((definition, tail)) = rest
                    .strip_prefix(": in function <")
                    .and_then(|source| self.location(source, true))
                    .filter(|(_, tail)| tail.starts_with('>'))
                {
                    rendered.push_str(": in function <");
                    rendered.push_str(&definition);
                    rendered.push_str(tail);
                } else {
                    rendered.push_str(rest);
                }
            } else {
                rendered.push_str(line);
            }
        }
        rendered
    }

    fn location<'a>(&self, text: &'a str, definition: bool) -> Option<(String, &'a str)> {
        let (origin, rest) = self.source(text)?;
        let rest = rest.strip_prefix(':')?;
        let end = rest.bytes().take_while(u8::is_ascii_digit).count();
        let number: usize = rest[..end].parse().ok()?;
        let tail = &rest[end..];
        if !tail.starts_with([':', '>']) && !tail.is_empty() {
            return None;
        }
        let line = if definition {
            origin
                .definitions
                .iter()
                .find(|entry| entry.generated_line == number)
                .map(|entry| entry.line)
        } else {
            None
        }
        .or_else(|| origin.runtime_lines.get(number.checked_sub(1)?).copied())
        .filter(|&line| line != 0)
        .or_else(|| (definition && number == 1).then_some(1));
        let location = match line {
            Some(line) => format!("{}:{line}", origin.label),
            None => format!("{}:{number}", origin.chunk_name.trim_start_matches('=')),
        };
        Some((location, tail))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Detail {
    Help,
    Source,
}

pub(crate) fn describe(
    lua: &Lua,
    function: &Function,
    name: &str,
    detail: Detail,
) -> mlua::Result<String> {
    let unavailable = || Error::runtime(format!("no Fino source for '{name}'"));
    let info = function.info();
    let source = info.source.as_deref().ok_or_else(unavailable)?;
    let line = info.line_defined.ok_or_else(unavailable)?;
    let catalog = lua
        .named_registry_value::<Option<AnyUserData>>(REGISTRY)?
        .ok_or_else(unavailable)?;
    let catalog = catalog.borrow::<Catalog>()?;
    let (origins, _) = source
        .strip_prefix('=')
        .and_then(|source| catalog.source(source))
        .filter(|(_, tail)| tail.is_empty())
        .ok_or_else(unavailable)?;
    let definition = origins
        .definitions
        .iter()
        .find(|d| d.generated_line == line)
        .ok_or_else(unavailable)?;
    let location = format!(
        "{}:{}:{}",
        origins.label, definition.line, definition.column
    );
    match detail {
        Detail::Help => {
            let mut help = format!("{name} {}", definition.params);
            if let Some(hint) = &definition.return_hint {
                help.push_str(" -> ");
                help.push_str(hint);
            }
            if let Some(doc) = &definition.doc {
                help.push('\n');
                help.push_str(doc);
            }
            Ok(format!("{help}\n{location}"))
        }
        Detail::Source => Ok(format!("{location}\n{}", definition.source)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_trace_recovers_long_source_names_and_preserves_the_cause() -> mlua::Result<()> {
        let lua = Lua::new();
        let path = format!("{}/row.clj", "x".repeat(MAX_DEBUG_NAME));
        let name = register(
            &lua,
            &path,
            format!("=generated Luau for {path}"),
            &[],
            vec![11, 12],
        )?;
        let callback = lua.create_function(|_, ()| {
            Err::<(), _>(Error::external(std::io::Error::other("host failure")))
        })?;
        let error = lua
            .load("local callback = ...\ncallback()")
            .set_name(name)
            .call::<()>(callback)
            .unwrap_err();
        let error = remap_runtime_error(&lua, error);
        assert!(error.downcast_ref::<std::io::Error>().is_some());
        let trace = error.to_string();
        assert!(trace.contains("host failure"), "{trace}");
        assert!(trace.contains(&format!("{path}:12:")), "{trace}");
        Ok(())
    }

    #[test]
    fn handwritten_coroutine_wrapper_keeps_its_location_and_literal_message() -> mlua::Result<()> {
        let lua = Lua::new();
        let name = register(
            &lua,
            "rows.clj",
            "=generated Luau for rows.clj".to_owned(),
            &[],
            vec![9],
        )?;
        let payload = format!(
            "literal:7: {}:1: keep this verbatim",
            name.trim_start_matches('=')
        );
        let fail: Function = lua
            .load("return function(message) error(message) end")
            .set_name(name)
            .eval()?;
        let error = lua
            .load("local fail, message = ...\ncoroutine.wrap(fail)(message)")
            .set_name("@caller.luau")
            .call::<()>((fail, payload.as_str()))
            .unwrap_err();
        let trace = remap_runtime_error(&lua, error).to_string();
        assert!(
            trace.starts_with(&format!(
                "runtime error: caller.luau:2: rows.clj:9: {payload}"
            )),
            "{trace}"
        );
        Ok(())
    }
}
