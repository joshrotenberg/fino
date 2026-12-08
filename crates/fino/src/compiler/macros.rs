//! Macro transformers receive immutable caller syntax in an isolated Luau VM.
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use mlua::{AnyUserData, FromLua, Function, Lua, Table, UserData, UserDataFields, Value};

use super::{Form, Reader};
use crate::{InterruptHandle, modules::SourceFiles};

impl Form {
    fn occupied_names(&self, names: &mut HashSet<String>) {
        if self.fresh_id.is_none() {
            // A dotted field access can be the only use of a free receiver.
            names.insert(self.raw.split('.').next().unwrap().to_owned());
        }
        for child in &self.children {
            child.occupied_names(names);
        }
    }

    fn bind_fresh_names(&mut self, names: &mut FreshNames) {
        if let Some(id) = self.fresh_id {
            self.raw = names.fresh(id, &self.raw).to_owned();
        }
        for child in &mut self.children {
            child.bind_fresh_names(names);
        }
    }
}

// Resolve generated symbol identities only after all macros have finished.
struct FreshNames {
    occupied: HashSet<String>,
    chosen: HashMap<usize, String>,
}

impl FreshNames {
    fn fresh(&mut self, id: usize, hint: &str) -> &str {
        self.chosen.entry(id).or_insert_with(|| {
            for n in id.. {
                let name = format!("{hint}__{n}");
                if self.occupied.insert(name.clone()) {
                    return name;
                }
            }
            unreachable!("exhausted generated names")
        })
    }
}

// Immutable syntax values preserve caller coordinates when passed through a
// transformer. Reading .items returns an ordinary, independently editable array.
impl UserData for Form {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("token", |_, node| Ok(node.raw.clone()));
        fields.add_field_method_get("items", |lua, node| {
            lua.create_sequence_from(node.children.clone())
        });
    }
}

impl FromLua for Form {
    fn from_lua(value: Value, lua: &Lua) -> mlua::Result<Self> {
        Ok(AnyUserData::from_lua(value, lua)?.borrow::<Self>()?.clone())
    }
}

fn interface(lua: &Lua) -> mlua::Result<Table> {
    let api = lua.create_table()?;
    for (name, token) in [("list", "("), ("vector", "[")] {
        api.set(
            name,
            lua.create_function(move |_, (anchor, children): (Form, Vec<Form>)| {
                Ok(Form {
                    raw: token.into(),
                    fresh_id: None,
                    authored: false,
                    origin: anchor.origin,
                    children,
                })
            })?,
        )?;
    }
    api.set(
        "symbol",
        lua.create_function(|_, (anchor, raw): (Form, String)| {
            let mut reader = Reader {
                source: &raw,
                pos: 0,
            };
            let token = reader.token().map_err(mlua::Error::runtime)?;
            if token.raw != raw || matches!(token.raw, "(" | ")" | "[" | "]" | "{" | "}") {
                return Err(mlua::Error::runtime("symbol expects one atom"));
            }
            Ok(Form {
                raw,
                fresh_id: None,
                authored: false,
                origin: anchor.origin,
                children: Vec::new(),
            })
        })?,
    )?;
    let sequence = Cell::new(0usize);
    api.set(
        "gensym",
        lua.create_function(move |_, (anchor, hint): (Form, String)| {
            if !super::name(&hint) {
                return Err(mlua::Error::runtime("gensym expects a binding name"));
            }
            sequence.set(sequence.get() + 1);
            Ok(Form {
                raw: hint,
                fresh_id: Some(sequence.get()),
                authored: false,
                origin: anchor.origin,
                children: Vec::new(),
            })
        })?,
    )?;
    Ok(api)
}

fn site(path: &Path, source: &str, pos: usize, problem: impl std::fmt::Display) -> String {
    format!(
        "{}:{}",
        path.display(),
        Reader { source, pos }.error(pos, &problem.to_string())
    )
}

struct Expander<'a> {
    files: &'a SourceFiles,
    lua: Lua,
    interface: Table,
    macros: HashMap<String, Function>,
    rewrites: usize,
    path: &'a Path,
    source: &'a str,
}

impl Expander<'_> {
    fn import(&mut self, node: &Form) -> Result<(), String> {
        let error = |form: &Form, msg: &str| site(self.path, self.source, form.origin.start, msg);
        let [_, path, names] = node.children.as_slice() else {
            return Err(error(
                node,
                "require-macros expects a relative file and a vector of names",
            ));
        };
        let relative: String = serde_json::from_str(&path.raw)
            .map_err(|_| error(path, "require-macros expects a quoted path"))?;
        if names.raw != "[" {
            return Err(error(names, "expected a vector of macro names"));
        }
        let resolved = self
            .files
            .resolve_relative(self.path, &relative)
            .map_err(|msg| error(path, &msg))?;
        let value = crate::modules::eval_with_sources(&self.lua, &resolved, self.files)
            .map_err(|e| error(path, &crate::remap_runtime_error(&self.lua, e).to_string()))?;
        let exports = Table::from_lua(value, &self.lua).map_err(|e| error(path, &e.to_string()))?;
        for name in &names.children {
            let f: Function = exports.raw_get(name.raw.as_str()).map_err(|_| {
                error(
                    name,
                    &format!("{} does not export macro {}", relative, name.raw),
                )
            })?;
            if self.macros.insert(name.raw.clone(), f).is_some() {
                return Err(error(
                    name,
                    &format!("duplicate imported macro {}", name.raw),
                ));
            }
        }
        Ok(())
    }

    fn expand(&mut self, mut node: Form, depth: usize) -> Result<Form, String> {
        if depth > 128 {
            return Err(site(
                self.path,
                self.source,
                node.origin.start,
                "macro expansion nested too deeply",
            ));
        }
        if node.raw == "("
            && let Some(head) = node.children.first()
            && head.fresh_id.is_none()
            && let Some(transform) = self.macros.get(&head.raw)
        {
            self.rewrites += 1;
            if self.rewrites > 1024 {
                return Err(site(
                    self.path,
                    self.source,
                    node.origin.start,
                    "macro expansion limit reached",
                ));
            }
            let replacement = transform
                .call::<Form>((self.interface.clone(), node.clone()))
                .map_err(|e| {
                    let error = crate::remap_runtime_error(&self.lua, e);
                    site(
                        self.path,
                        self.source,
                        node.origin.start,
                        format!("expanding {}: {error}", head.raw),
                    )
                })?;
            return self.expand(replacement, depth + 1);
        }
        node.children = node
            .children
            .into_iter()
            .map(|child| self.expand(child, depth + 1))
            .collect::<Result<_, _>>()?;
        Ok(node)
    }
}

// A transformer can itself use macros. Its compiler gets a new VM, so an
// import cycle must be tracked across VMs. Ordinary runtime imports use the
// per-VM module cache independently.
thread_local! {
    static MACRO_IMPORTS: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

struct ImportGuard;

impl ImportGuard {
    fn enter(path: &Path) -> Result<Self, String> {
        let key = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        MACRO_IMPORTS.with_borrow_mut(|stack| {
            if let Some(error) = crate::modules::cycle(stack, &key) {
                return Err(format!("macro expansion: {error}"));
            }
            stack.push(key);
            Ok(Self)
        })
    }
}

impl Drop for ImportGuard {
    fn drop(&mut self) {
        MACRO_IMPORTS.with_borrow_mut(|stack| {
            stack.pop();
        });
    }
}

pub(super) fn expand(
    path: &Path,
    source: &str,
    forms: Vec<Form>,
    files: &SourceFiles,
) -> Result<Vec<Form>, String> {
    let _guard = ImportGuard::enter(path)?;
    let lua = Lua::new();
    if let Some(interrupt) = InterruptHandle::active() {
        interrupt.check().map_err(|e| e.to_string())?;
        interrupt.install_vm_hook(&lua);
    }
    let interface = interface(&lua).map_err(|error| error.to_string())?;
    let mut expander = Expander {
        files,
        lua,
        interface,
        macros: HashMap::new(),
        rewrites: 0,
        path,
        source,
    };
    let mut program = Vec::new();
    for form in forms {
        if form.is_call("require-macros") {
            if !program.is_empty() {
                return Err(site(
                    path,
                    source,
                    form.origin.start,
                    "macro imports must precede code",
                ));
            }
            expander.import(&form)?;
        } else {
            program.push(expander.expand(form, 0)?);
        }
    }
    let mut names = FreshNames {
        occupied: HashSet::new(),
        chosen: HashMap::new(),
    };
    for form in &program {
        form.occupied_names(&mut names.occupied);
    }
    for form in &mut program {
        form.bind_fresh_names(&mut names);
    }
    Ok(program)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::frontend::Generated;

    fn compile(path: &Path, source: &str) -> Result<Generated, String> {
        crate::compiler::compile_with_sources(path, source, &SourceFiles::default())
            .map(|(code, _)| code)
    }

    #[test]
    fn macro_cycles_report_the_chain_and_allow_retry() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.clj");
        let second = dir.path().join("second.clj");
        let entry = "(require-macros \"./second\" [m])\n(m 42)";
        fs::write(&first, entry).unwrap();
        fs::write(&second, "(require-macros \"./first\" [again]) {}").unwrap();
        let error = compile(&first, entry).unwrap_err();
        assert!(error.contains("macro expansion: cyclic import"), "{error}");
        assert!(
            error.contains("first.clj") && error.contains("second.clj"),
            "{error}"
        );

        fs::write(&second, "{:m (fn [s call] (get call.items 2))}").unwrap();
        let generated = compile(&first, entry).unwrap();
        assert_eq!(Lua::new().load(&generated.text).eval::<u32>().unwrap(), 42);
        assert!(
            generated
                .spans
                .iter()
                .any(|(output, input)| &generated.text[output.clone()] == "42"
                    && &entry[input.clone()] == "42")
        );
    }

    #[test]
    fn generated_bindings_avoid_later_constructed_identifiers() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("macro.clj"),
            r#"{:sum (fn [s call]
                (let [fresh (s.gensym call "tmp")
                      ordinary (s.symbol call "tmp__1")
                      bind (s.symbol call "let")
                      args call.items
                      body (s.list call [(s.symbol call "+") fresh ordinary])
                      inner (s.list call [bind (s.vector call [fresh (get args 3)]) body])]
                  (s.list call [bind (s.vector call [ordinary (get args 2)]) inner])))}"#,
        )
        .unwrap();
        let source = "(require-macros \"./macro\" [sum]) (sum 40 3)";
        let generated = compile(&dir.path().join("caller.clj"), source).unwrap();
        assert_eq!(Lua::new().load(&generated.text).eval::<i64>().unwrap(), 43);
    }
}
