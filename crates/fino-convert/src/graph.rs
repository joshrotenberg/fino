use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt,
};

use crate::{ConvertedModule, Diagnostic, Dialect, convert_module};

/// A module supplied by a caller's in-memory resolver.
#[derive(Clone, Copy)]
pub struct GraphSource<'a> {
    pub dialect: Dialect,
    pub source: &'a str,
    /// Import strings as seen by `require`, mapped to resolved logical paths.
    pub imports: &'a BTreeMap<&'a str, &'a str>,
}

/// A converted graph whose entry has module ID zero.
#[derive(Debug)]
pub struct ConvertedGraph {
    modules: Vec<GraphModule>,
}

impl ConvertedGraph {
    /// Module IDs are indices into this slice.
    pub fn modules(&self) -> &[GraphModule] {
        &self.modules
    }
}

#[derive(Debug)]
pub struct GraphModule {
    pub converted: ConvertedModule,
    pub imports: BTreeMap<String, usize>,
}

#[derive(Debug)]
pub enum GraphError {
    MissingEntry {
        path: String,
    },
    MissingImport {
        importer: String,
        specifier: String,
        target: String,
    },
    Conversion {
        path: String,
        line: usize,
        column: usize,
        diagnostic: Diagnostic,
    },
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingEntry { path } => write!(f, "missing entry module {path:?}"),
            Self::MissingImport {
                importer,
                specifier,
                target,
            } => write!(
                f,
                "{importer}: import {specifier:?} resolves to missing module {target:?}"
            ),
            Self::Conversion {
                path,
                line,
                column,
                diagnostic,
            } => write!(f, "{path}:{line}:{column}: {diagnostic}"),
        }
    }
}

impl std::error::Error for GraphError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Conversion { diagnostic, .. } => Some(diagnostic),
            _ => None,
        }
    }
}

/// Convert a pre-resolved graph without opening files or creating a VM.
///
/// Resolve each reachable logical path once. Module IDs follow breadth-first
/// traversal, visiting each module's declared imports in specifier order.
/// The caller supplies the complete import map, including deferred imports.
pub fn convert_graph<'a>(
    entry: &'a str,
    mut resolve: impl FnMut(&str) -> Option<GraphSource<'a>>,
) -> Result<ConvertedGraph, GraphError> {
    let root = resolve(entry).ok_or_else(|| GraphError::MissingEntry {
        path: entry.to_owned(),
    })?;
    let mut pending = vec![(entry, root)];
    let mut ids = BTreeMap::from([(entry, 0)]);
    let mut modules = Vec::new();
    while let Some(&(path, module)) = pending.get(modules.len()) {
        let converted =
            convert_module(path, module.source, module.dialect).map_err(|diagnostic| {
                let before = module.source.get(..diagnostic.span.start).unwrap_or("");
                GraphError::Conversion {
                    path: path.to_owned(),
                    line: before.bytes().filter(|&byte| byte == b'\n').count() + 1,
                    column: before.rsplit('\n').next().unwrap_or("").chars().count() + 1,
                    diagnostic,
                }
            })?;
        let mut imports = BTreeMap::new();
        for (&specifier, &target) in module.imports {
            let id = match ids.entry(target) {
                Entry::Occupied(existing) => *existing.get(),
                Entry::Vacant(slot) => {
                    let dependency = resolve(target).ok_or_else(|| GraphError::MissingImport {
                        importer: path.to_owned(),
                        specifier: specifier.to_owned(),
                        target: target.to_owned(),
                    })?;
                    let id = pending.len();
                    pending.push((target, dependency));
                    *slot.insert(id)
                }
            };
            imports.insert(specifier.to_owned(), id);
        }
        modules.push(GraphModule { converted, imports });
    }
    Ok(ConvertedGraph { modules })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_aliases_and_cycles_once() {
        let root_imports = BTreeMap::from([("./b", "app/b.lua"), ("alias", "app/b.lua")]);
        let child_imports = BTreeMap::from([("./a", "app/a.lua")]);
        let mut requests = Vec::new();
        let graph = convert_graph("app/a.lua", |path| {
            requests.push(path.to_owned());
            let (source, imports) = match path {
                "app/a.lua" => ("return require('./b')", &root_imports),
                "app/b.lua" => (
                    "return function() return require('./a') end",
                    &child_imports,
                ),
                _ => return None,
            };
            Some(GraphSource {
                source,
                dialect: Dialect::Lua51,
                imports,
            })
        })
        .unwrap();

        assert_eq!(requests, ["app/a.lua", "app/b.lua"]);
        assert_eq!(
            graph.modules()[0].imports,
            BTreeMap::from([("./b".into(), 1), ("alias".into(), 1)])
        );
        assert_eq!(
            graph.modules()[1].imports,
            BTreeMap::from([("./a".into(), 0)])
        );
    }

    #[test]
    fn identifies_missing_sources_and_keeps_a_child_diagnostic_span() {
        assert!(matches!(
            convert_graph("app/a.lua", |_| None),
            Err(GraphError::MissingEntry { path }) if path == "app/a.lua"
        ));
        let source = "return require('./missing')";
        let imports = BTreeMap::from([("./missing", "app/b.lua")]);
        let missing = convert_graph("app/a.lua", |path| {
            (path == "app/a.lua").then_some(GraphSource {
                source,
                dialect: Dialect::Lua51,
                imports: &imports,
            })
        })
        .unwrap_err();
        assert!(matches!(
            missing,
            GraphError::MissingImport { importer, specifier, target }
                if importer == "app/a.lua" && specifier == "./missing" && target == "app/b.lua"
        ));

        let bad = "-- café\nlocal value <close> = nil";
        let empty = BTreeMap::new();
        let error = convert_graph("app/a.lua", |path| {
            let (source, imports) = match path {
                "app/a.lua" => (source, &imports),
                "app/b.lua" => (bad, &empty),
                _ => return None,
            };
            Some(GraphSource {
                source,
                dialect: Dialect::Lua54,
                imports,
            })
        })
        .unwrap_err();
        assert!(error.to_string().starts_with("app/b.lua:2:14:"));
        let GraphError::Conversion { diagnostic, .. } = error else {
            panic!("expected a conversion diagnostic");
        };
        assert_eq!(&bad[diagnostic.span], "close");
    }
}
