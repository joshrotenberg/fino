//! Keep authored definitions with the VM. A closure's immutable debug source
//! identifies a revision even if a host replaces its environment. Identical
//! loads share a snapshot, and calls never add entries to the catalog.
use std::{collections::HashMap, sync::Arc};

use crate::frontend::Definition;
use mlua::{AnyUserData, Error, Function, Lua};

const REGISTRY: &str = "fino::definition_origins";

#[derive(Eq, Hash, PartialEq)]
struct Origins {
    label: String,
    chunk_name: String,
    definitions: Vec<Definition>,
}

#[derive(Default)]
struct Catalog {
    names: HashMap<Arc<Origins>, String>,
    by_name: HashMap<String, Arc<Origins>>,
}

/// Return the debug name to pass to Luau when loading this chunk.
pub(crate) fn register(
    lua: &Lua,
    label: &str,
    chunk_name: String,
    definitions: &[Definition],
) -> mlua::Result<String> {
    if definitions.is_empty() {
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
    };
    let mut catalog = catalog.borrow_mut::<Catalog>()?;
    if let Some(name) = catalog.names.get(&origins) {
        return Ok(name.clone());
    }
    let name = format!(
        "=[fino {}] {}",
        catalog.names.len() + 1,
        origins.chunk_name.trim_start_matches('=')
    );
    let origins = Arc::new(origins);
    catalog.names.insert(origins.clone(), name.clone());
    catalog.by_name.insert(name.clone(), origins);
    Ok(name)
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
    let origins = catalog.by_name.get(source).ok_or_else(unavailable)?;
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
