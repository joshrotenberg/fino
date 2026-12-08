//! Rebuild one closure or workspace method factory from a literal export map.
//! The ordinary emitter resolves captures, including macro-generated names and type aliases.
use std::{fmt, mem, path::Path};

use super::{Emitter, Form, Generated, HashSet, Reader, Result, SourceFiles};

pub(crate) enum ReloadTarget {
    Export(String),
    WorkspaceMethod(String),
}

impl fmt::Display for ReloadTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Export(name) => f.write_str(name),
            Self::WorkspaceMethod(name) => write!(f, "workspace.{name}"),
        }
    }
}

#[derive(Default)]
pub(super) struct References {
    pub reads: HashSet<String>,
    pub writes: HashSet<String>,
}

/// Names at the loaded module's export site that cannot be reconstructed.
#[derive(Default)]
pub(crate) struct LoadedBindings(HashSet<String>);

// Observe the original emitter, including writes inside sibling functions.
// Track the exact expanded export map and its enclosing binding vectors, even
// when a macro has given multiple forms identical source spans.
pub(super) struct LoadingBindings<'a> {
    pub exports: &'a Form,
    binding_specs: Vec<&'a Form>,
    pub scope: Vec<(String, String)>,
    pub unstable: HashSet<String>,
    aliases: Vec<(String, String)>,
}

impl<'a> LoadingBindings<'a> {
    pub fn for_tail(mut form: &'a Form) -> Option<Self> {
        let mut binding_specs = Vec::new();
        while form.is_call("let") || form.is_call("do") {
            if form.is_call("let") {
                binding_specs.push(form.children.get(1)?);
            }
            form = form.children.last()?;
        }
        (form.raw() == "{").then(|| Self {
            exports: form,
            binding_specs,
            scope: Vec::new(),
            unstable: HashSet::new(),
            aliases: Vec::new(),
        })
    }

    pub fn tracks(&self, spec: &Form) -> bool {
        self.binding_specs
            .iter()
            .any(|&item| std::ptr::eq(item, spec))
    }

    pub fn declare(&mut self, locals: &[(String, String)], safe: bool, alias: Option<String>) {
        if !safe {
            self.unstable
                .extend(locals.iter().map(|(_, local)| local.clone()));
        } else if let (Some(alias), [(_, local)]) = (alias, locals) {
            self.aliases.push((local.clone(), alias));
        }
    }

    pub fn finish(mut self) -> LoadedBindings {
        // Aliases are in lexical declaration order. Older live closures can
        // still access the state behind an alias after its initializer changes.
        for (local, alias) in self.aliases {
            if self.unstable.contains(&alias) {
                self.unstable.insert(local);
            }
        }
        // An edit may move or shadow a declaration. If the old module had
        // multiple outer bindings with this spelling, choose conservatively.
        LoadedBindings(
            self.scope
                .into_iter()
                .filter_map(|(source, local)| self.unstable.contains(&local).then_some(source))
                .collect(),
        )
    }
}

struct Declaration<'a> {
    bindings: std::ops::Range<usize>,
    origin: &'a Form,
    initializer: &'a Form,
    rebuildable: bool,
    uses: HashSet<String>,
    code: Generated,
}

struct Selection<'a> {
    emitter: Emitter<'a>,
    declarations: Vec<Declaration<'a>>,
}

pub(crate) fn compile_reload(
    path: &Path,
    source: &str,
    target: &ReloadTarget,
    loaded: &LoadedBindings,
) -> Result<Generated> {
    let forms = super::expanded_forms(path, source, &SourceFiles::default())?;
    let mut emitter = Emitter::new(Reader { source, pos: 0 });
    emitter.references = Some(References::default());
    let mut output = mem::take(&mut emitter.out);
    let mut selection = Selection {
        emitter,
        declarations: Vec::new(),
    };
    selection
        .select(&forms, target, loaded, &mut output)
        .map_err(|error| format!("{}:{error}", path.display()))?;
    Ok(output)
}

impl<'a> Selection<'a> {
    fn select(
        &mut self,
        program: &'a [Form],
        target: &ReloadTarget,
        loaded: &LoadedBindings,
        output: &mut Generated,
    ) -> Result<()> {
        let Some((tail, earlier)) = program.split_last() else {
            return Err(self.emitter.reader.error(0, "expected a script expression"));
        };
        self.emitter.register_exported_types(earlier)?;
        for statement in earlier {
            if statement.is_call("defn") {
                let start = self.emitter.locals.len();
                self.emitter
                    .with_origin(statement, |e| e.definition(statement))?;
                self.save(start, statement, statement, true);
            } else if statement.is_call("export-type") {
                self.emitter
                    .with_origin(statement, |e| e.export_type(statement))?;
                output.append(mem::take(&mut self.emitter.out));
            } else {
                self.skip(statement)?;
            }
        }
        let exports = self.export_map(tail)?;
        let value = match target {
            ReloadTarget::Export(name) => self.map_value(exports, name, "export")?,
            ReloadTarget::WorkspaceMethod(name) => {
                let methods = self.map_value(exports, "workspace-methods", "export")?;
                if methods.raw() != "{" {
                    return Err(self
                        .emitter
                        .err(methods, "expected a literal workspace-methods map"));
                }
                let factory = self.map_value(methods, name, "workspace method")?;
                self.validate_factory(factory)?;
                factory
            }
        };
        if !value.is_call("fn") && self.emitter.resolve(value.raw()).is_none() {
            return Err(self.emitter.err(
                value,
                "reload expects a function literal or a local function binding",
            ));
        }
        self.emitter.statement(value, true)?;
        let result = mem::take(&mut self.emitter.out);
        let References { mut reads, writes } = self.emitter.references.take().unwrap();
        let mut chunks = vec![result];
        for declaration in self.declarations.drain(..).rev() {
            let bindings = &self.emitter.locals[declaration.bindings];
            if let Some((source_name, _)) = bindings.iter().find(|(_, local)| reads.contains(local))
            {
                if loaded.0.contains(source_name) {
                    return Err(self.emitter.err(declaration.origin,
                        &format!("cannot reload '{target}': captured binding '{source_name}' belongs to mutable or non-replayable state in the loaded module")));
                }
                if !declaration.rebuildable
                    || bindings.iter().any(|(_, local)| writes.contains(local))
                {
                    return Err(self.emitter.err(declaration.origin,
                        &format!("cannot reload '{target}': captured binding '{source_name}' has mutable state or needs an initializer that cannot be replayed")));
                }
                reads.extend(declaration.uses);
                chunks.push(declaration.code);
            }
        }
        for chunk in chunks.into_iter().rev() {
            output.append(chunk);
        }
        Ok(())
    }

    fn validate_factory(&self, value: &Form) -> Result<()> {
        // Constructing a method on the live workspace must only create a closure.
        let factory = if value.is_call("fn") {
            Some(value)
        } else {
            self.emitter.resolve(value.raw()).and_then(|local| {
                self.declarations.iter().find_map(|decl| {
                    self.emitter.locals[decl.bindings.clone()]
                        .iter()
                        .any(|(_, binding)| binding == local)
                        .then_some(decl.initializer)
                })
            })
        };
        if let Some(factory) = factory
            && returns_function_literal(&self.emitter, factory)?
        {
            Ok(())
        } else {
            Err(self.emitter.err(
                factory.unwrap_or(value),
                "workspace method factory must directly return a function literal",
            ))
        }
    }

    fn map_value(&mut self, map: &'a Form, name: &str, kind: &str) -> Result<&'a Form> {
        let mut selected = None;
        let mut keys = HashSet::new();
        for pair in map.children.chunks(2) {
            let [key, value] = pair else {
                return Err(self.emitter.err(&pair[0], "map needs key/value pairs"));
            };
            let key_name = self.emitter.key(key)?;
            if !keys.insert(key_name) {
                return Err(self.emitter.err(key, "duplicate map key"));
            }
            if key_name == name {
                selected = Some(value);
            } else {
                self.skip(value)?;
            }
        }
        selected.ok_or_else(|| {
            self.emitter
                .err(map, &format!("no {kind} '{name}' in source"))
        })
    }

    /// Descend only through the actual tail of the module, retaining lexical
    /// declarations. A discarded statement is compiled to detect assignments
    /// but its code is never included in the reload chunk.
    fn export_map(&mut self, mut tail: &'a Form) -> Result<&'a Form> {
        while tail.is_call("let") || tail.is_call("do") {
            let mut body = &tail.children[1..];
            if tail.is_call("let") {
                let (spec, rest) = body
                    .split_first()
                    .ok_or_else(|| self.emitter.err(tail, "let expects a binding vector"))?;
                let mut forms = self.emitter.sequence(spec, "[")?;
                while !forms.is_empty() {
                    let start = self.emitter.locals.len();
                    let builtin_require = self.emitter.resolve("require").is_none();
                    let (pattern, init) = self
                        .emitter
                        .with_origin(spec, |emitter| emitter.let_binding(spec, &mut forms))?;
                    let rebuildable = pattern.raw() != "{" && replayable(init, builtin_require);
                    self.save(start, pattern, init, rebuildable);
                }
                body = rest;
            }
            let (last, earlier) = body.split_last().ok_or_else(|| {
                self.emitter
                    .err(tail, "reload expects a literal export map")
            })?;
            for statement in earlier {
                self.skip(statement)?;
            }
            tail = last;
        }
        if tail.raw() != "{" {
            return Err(self
                .emitter
                .err(tail, "reload expects a literal export map"));
        }
        Ok(tail)
    }

    fn save(&mut self, start: usize, origin: &'a Form, initializer: &'a Form, rebuildable: bool) {
        self.declarations.push(Declaration {
            bindings: start..self.emitter.locals.len(),
            origin,
            initializer,
            rebuildable,
            uses: mem::take(&mut self.emitter.references.as_mut().unwrap().reads),
            code: mem::take(&mut self.emitter.out),
        });
    }

    fn skip(&mut self, statement: &Form) -> Result<()> {
        self.emitter.statement(statement, false)?;
        self.emitter.out = Generated::default();
        self.emitter.references.as_mut().unwrap().reads.clear();
        Ok(())
    }
}

fn returns_function_literal(emitter: &Emitter<'_>, form: &Form) -> Result<bool> {
    if !form.is_call("fn") && !form.is_call("defn") {
        return Ok(false);
    }
    let mut parts = &form.children[1..];
    if form.is_call("defn") {
        emitter.annotation(&mut parts)?;
        let Some((_, rest)) = parts.split_first() else {
            return Ok(false);
        };
        parts = rest;
        if parts.first().is_some_and(|doc| doc.raw().starts_with('"')) {
            parts = &parts[1..];
        }
    }
    let Some((params, body)) = parts.split_first() else {
        return Ok(false);
    };
    if params.raw() != "[" {
        return Ok(false);
    }
    Ok(match body {
        [result] => result.is_call("fn"),
        [doc, result] => doc.raw().starts_with('"') && result.is_call("fn"),
        _ => false,
    })
}

// New tables would silently reset a captured identity. Only scalar literals,
// plain aliases, function definitions, and literal module imports are safe to
// reconstruct. In particular, a locally rebound 'require' is an ordinary call.
pub(super) fn replayable(init: &Form, builtin_require: bool) -> bool {
    let token = init.raw();
    init.is_call("fn")
        || (builtin_require
            && init.is_call("require")
            && matches!(&init.children[1..], [spec] if spec.raw().starts_with('"')))
        || token.starts_with(['"', ':'])
        || token.parse::<f64>().is_ok_and(f64::is_finite)
        || super::name(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::{Function, Lua};

    fn reload(source: &str) -> Result<Generated> {
        compile_reload(
            Path::new("module.clj"),
            source,
            &ReloadTarget::Export("refresh".to_owned()),
            &LoadedBindings::default(),
        )
    }

    #[test]
    fn only_transitive_lexical_helpers_are_rebuilt() {
        let source = r#"
            (defn helper [n] (+ n 1))
            (error "top-level")
            (let [not-needed (error "unused initializer")
                  seed 2
                  helper (fn [n] (+ seed (helper n)))
                  refresh (fn [^number n] (helper n))]
              (error "unused statement")
              {:other (error "unused export") :refresh refresh})"#;
        let code = reload(source).unwrap();
        assert!(!code.text.contains("error"), "{}", code.text);
        let vm = Lua::new();
        let func: Function = vm.load(code.text).eval().unwrap();
        assert_eq!(func.call::<i64>(4).unwrap(), 7);
    }

    #[test]
    fn parameter_type_dependencies_are_selected_without_unrelated_imports() {
        let source = r#"(let [types (require "./types")
                              other (require "./unrelated")]
                         {:refresh (fn [^types.Row row] row)})"#;
        let code = reload(source).unwrap().text;
        assert!(code.contains("require(\"./types\")"), "{code}");
        assert!(code.contains("row: types.Row"), "{code}");
        assert!(!code.contains("unrelated"), "{code}");
    }

    #[test]
    fn reload_preserves_the_modules_exported_type_aliases() -> mlua::Result<()> {
        let code = reload(
            r#"(export-type Row {:total number})
               (defn refresh [^[Row] rows] (let [row (get rows 1)] row.total))
               {:refresh refresh}"#,
        )
        .unwrap()
        .text;
        assert!(
            code.contains("export type Row = { total: number }"),
            "{code}"
        );
        assert!(code.contains("function refresh(rows: {Row})"), "{code}");
        let vm = Lua::new();
        let function: Function = vm.load(code).eval()?;
        let row = vm.create_table_from([("total", 12)])?;
        let rows = vm.create_sequence_from([row])?;
        assert_eq!(function.call::<i64>(rows)?, 12);
        Ok(())
    }

    #[test]
    fn factory_body_detection_skips_a_defn_array_return_hint() {
        // Check syntax only. Luau still checks the declared return type.
        let source = r#"(defn ^[number] factory [row] (fn [] row.total))"#;
        let mut reader = Reader { source, pos: 0 };
        let form = Form::read(&mut reader, 0).unwrap_or_else(|error| panic!("{error}"));
        assert!(returns_function_literal(&Emitter::new(reader), &form).unwrap());
    }

    #[test]
    fn written_bindings_and_effectful_captures_are_refused() {
        for source in [
            r#"(let [counter (print "initializing")] {:refresh (fn [] counter)})"#,
            "(let [counter {}] {:refresh (fn [] counter)})",
            "(let [counter 0] {:refresh (fn [] (set! counter 1))})",
            "(let [counter 0] (set! counter 2) {:refresh (fn [] counter)})",
            "(let [counter 0] {:other (fn [] (set! counter 2)) :refresh (fn [] counter)})",
            r#"(let [require print counter (require "./counter")] {:refresh (fn [] counter)})"#,
        ] {
            let message = reload(source).unwrap_err();
            assert!(message.contains("captured binding 'counter'"), "{message}");
        }
        let source =
            "(let [counter 2] {:refresh (fn [] counter) :other (fn [counter] (set! counter 3))})";
        let vm = Lua::new();
        let func: Function = vm.load(reload(source).unwrap().text).eval().unwrap();
        assert_eq!(func.call::<i64>(()).unwrap(), 2);
    }
}
