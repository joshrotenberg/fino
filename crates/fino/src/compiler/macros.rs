//! Macro transformers receive immutable caller syntax in an isolated Luau VM.
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    ops::Deref,
    path::Path,
    sync::Arc,
};

use mlua::{
    AnyUserData, FromLua, Function, Lua, Table, UserData, UserDataFields, Value, VmState,
    chunk::ChunkMode,
};

use super::{Form, Reader};
use crate::{
    InterruptHandle,
    modules::{ModuleId, SourceFiles},
};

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

// A syntax tree gets shared ownership only when it enters a transformer.
// The root and direct child paths fit inline. Only nested .items reads need
// to allocate a path, and every path keeps the same immutable tree alive.
#[derive(Clone)]
struct Syntax {
    tree: Arc<Form>,
    path: SyntaxPath,
}

#[derive(Clone)]
enum SyntaxPath {
    Root,
    Child(usize),
    Descendant(Vec<usize>),
}

impl Syntax {
    fn new(form: Form) -> Self {
        Self {
            tree: Arc::new(form),
            path: SyntaxPath::Root,
        }
    }

    fn child(&self, index: usize) -> Self {
        let path = match &self.path {
            SyntaxPath::Root => SyntaxPath::Child(index),
            SyntaxPath::Child(parent) => SyntaxPath::Descendant(vec![*parent, index]),
            SyntaxPath::Descendant(parent) => {
                let mut path = parent.clone();
                path.push(index);
                SyntaxPath::Descendant(path)
            }
        };
        Self {
            tree: self.tree.clone(),
            path,
        }
    }
}

impl Deref for Syntax {
    type Target = Form;

    fn deref(&self) -> &Form {
        match &self.path {
            SyntaxPath::Root => &self.tree,
            SyntaxPath::Child(index) => &self.tree.children[*index],
            SyntaxPath::Descendant(path) => path
                .iter()
                .fold(self.tree.as_ref(), |form, &index| &form.children[index]),
        }
    }
}

// Each .items read returns a fresh, independently editable array of handles.
impl UserData for Syntax {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("token", |_, node| Ok(node.raw.clone()));
        fields.add_field_method_get("items", |lua, node| {
            lua.create_sequence_from((0..node.children.len()).map(|index| node.child(index)))
        });
    }
}

impl FromLua for Syntax {
    fn from_lua(value: Value, lua: &Lua) -> mlua::Result<Self> {
        Ok(AnyUserData::from_lua(value, lua)?.borrow::<Self>()?.clone())
    }
}

impl FromLua for Form {
    fn from_lua(value: Value, lua: &Lua) -> mlua::Result<Self> {
        Ok((*Syntax::from_lua(value, lua)?).clone())
    }
}

fn interface(lua: &Lua) -> mlua::Result<Table> {
    let api = lua.create_table()?;
    for (name, token) in [("list", "("), ("vector", "[")] {
        api.set(
            name,
            lua.create_function(move |_, (anchor, children): (Syntax, Vec<Form>)| {
                Ok(Syntax::new(Form {
                    raw: token.into(),
                    fresh_id: None,
                    authored: false,
                    origin: anchor.origin.clone(),
                    children,
                }))
            })?,
        )?;
    }
    api.set(
        "symbol",
        lua.create_function(|_, (anchor, raw): (Syntax, String)| {
            let mut reader = Reader {
                source: &raw,
                pos: 0,
            };
            let token = reader.token().map_err(mlua::Error::runtime)?;
            if token.raw != raw || matches!(token.raw, "(" | ")" | "[" | "]" | "{" | "}") {
                return Err(mlua::Error::runtime("symbol expects one atom"));
            }
            Ok(Syntax::new(Form {
                raw,
                fresh_id: None,
                authored: false,
                origin: anchor.origin.clone(),
                children: Vec::new(),
            }))
        })?,
    )?;
    let sequence = Cell::new(0usize);
    api.set(
        "gensym",
        lua.create_function(move |_, (anchor, hint): (Syntax, String)| {
            if !super::name(&hint) {
                return Err(mlua::Error::runtime("gensym expects a binding name"));
            }
            sequence.set(sequence.get() + 1);
            Ok(Syntax::new(Form {
                raw: hint,
                fresh_id: Some(sequence.get()),
                authored: false,
                origin: anchor.origin.clone(),
                children: Vec::new(),
            }))
        })?,
    )?;
    Ok(api)
}

struct ConditionalTransformers {
    when: Function,
    cond: Function,
    lua: Lua,
}

impl ConditionalTransformers {
    fn load() -> Result<Self, String> {
        let bytecode = include_bytes!(concat!(env!("OUT_DIR"), "/conditionals.luauc"));
        let lua = Lua::new();
        lua.set_interrupt(|_| {
            InterruptHandle::check_active()?;
            Ok(VmState::Continue)
        });
        let exports: Table = lua
            .load(bytecode.as_slice())
            .set_name("=Fino conditional transformers")
            .set_mode(ChunkMode::Binary)
            .call(())
            .map_err(|error| error.to_string())?;
        Ok(Self {
            when: exports.raw_get("when").map_err(|error| error.to_string())?,
            cond: exports.raw_get("cond").map_err(|error| error.to_string())?,
            lua,
        })
    }
}

thread_local! {
    static CONDITIONALS: RefCell<Option<ConditionalTransformers>> = const { RefCell::new(None) };
}

fn with_conditionals<T>(
    apply: impl FnOnce(&ConditionalTransformers) -> mlua::Result<T>,
) -> Result<T, String> {
    CONDITIONALS.with(|cached| {
        let mut cached = cached
            .try_borrow_mut()
            .map_err(|_| "conditional transformer re-entry".to_owned())?;
        if cached.is_none() {
            *cached = Some(ConditionalTransformers::load()?);
        }
        apply(
            cached
                .as_ref()
                .expect("initialized conditional transformers"),
        )
        .map_err(|error| error.to_string())
    })
}

fn syntax_at(call: &Form, position: usize) -> mlua::Result<&Form> {
    call.children
        .get(position.wrapping_sub(1))
        .ok_or_else(|| mlua::Error::runtime("invalid conditional syntax position"))
}

pub(super) struct When<'a> {
    pub test: &'a Form,
    pub body: &'a [Form],
}

pub(super) fn lower_when(call: &Form) -> Result<When<'_>, String> {
    let (test, body, diagnostic): (Option<usize>, Option<usize>, Option<String>) =
        with_conditionals(|cached| cached.when.call(call.children.len()))?;
    let Some(test) = test else {
        return Err(diagnostic.unwrap_or_else(|| "expected a lowered when form".to_owned()));
    };
    let body = body
        .and_then(|position| call.children.get(position.wrapping_sub(1)..))
        .ok_or_else(|| "invalid when body position".to_owned())?;
    Ok(When {
        test: syntax_at(call, test).map_err(|error| error.to_string())?,
        body,
    })
}

type CondReply = (Option<Vec<[usize; 2]>>, Option<usize>, Option<String>);
type CondBranches<'a> = (Vec<[&'a Form; 2]>, Option<&'a Form>);
type CondDiagnostic<'a> = (Option<&'a Form>, String);

fn call_cond(cached: &ConditionalTransformers, call: &Form) -> mlua::Result<CondReply> {
    cached.lua.scope(|scope| {
        // mlua expires the callback on scope exit, including on an error.
        // Lua only receives positions and short-lived access to the token text.
        let token_at = scope.create_function(|lua, position: usize| {
            lua.create_string(syntax_at(call, position)?.raw())
        })?;
        cached.cond.call((call.children.len(), token_at))
    })
}

pub(super) fn lower_cond(call: &Form) -> Result<CondBranches<'_>, CondDiagnostic<'_>> {
    let invalid = |error: mlua::Error| (None, error.to_string());
    let (branches, fallback_or_anchor, diagnostic) =
        with_conditionals(|cached| call_cond(cached, call)).map_err(|error| (None, error))?;
    let fallback_or_anchor = fallback_or_anchor
        .map(|position| syntax_at(call, position))
        .transpose()
        .map_err(invalid)?;
    match branches {
        Some(branches) => {
            let branches = branches
                .into_iter()
                .map(|[test, body]| Ok([syntax_at(call, test)?, syntax_at(call, body)?]))
                .collect::<mlua::Result<_>>()
                .map_err(invalid)?;
            Ok((branches, fallback_or_anchor))
        }
        None => Err((
            fallback_or_anchor,
            diagnostic.unwrap_or_else(|| "expected lowered cond branches".to_owned()),
        )),
    }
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
            let input = Syntax::new(node);
            let replacement = transform
                .call::<Form>((&self.interface, input.clone()))
                .map_err(|e| {
                    let error = crate::remap_runtime_error(&self.lua, e);
                    site(
                        self.path,
                        self.source,
                        input.origin.start,
                        format!("expanding {}: {error}", input.children[0].raw),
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
    static MACRO_IMPORTS: RefCell<Vec<ModuleId>> = const { RefCell::new(Vec::new()) };
}

struct ImportGuard;

impl ImportGuard {
    fn enter(key: ModuleId) -> Result<Self, String> {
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
    let _guard = ImportGuard::enter(files.identity(path))?;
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

    use mlua::ObjectLike;

    use super::*;
    use crate::frontend::Generated;

    fn compile(path: &Path, source: &str) -> Result<Generated, String> {
        crate::compiler::compile_with_sources(path, source, &SourceFiles::default())
            .map(|(code, _)| code)
    }

    #[test]
    fn builtin_conditionals_return_original_forms() {
        let mut reader = Reader {
            source: "(when test (f 42)) (cond test (f 42) :else (g 43))",
            pos: 0,
        };
        let when = Form::read(&mut reader, 0).unwrap_or_else(|error| panic!("{error}"));
        reader.skip_trivia();
        let cond = Form::read(&mut reader, 0).unwrap_or_else(|error| panic!("{error}"));

        let lowered = lower_when(&when).unwrap();
        assert!(std::ptr::eq(lowered.test, &when.children[1]));
        assert!(std::ptr::eq(&lowered.body[0], &when.children[2]));

        let (branches, fallback) = lower_cond(&cond).unwrap_or_else(|(_, error)| panic!("{error}"));
        let [[test, body]] = branches.as_slice() else {
            panic!("expected one cond branch");
        };
        assert!(std::ptr::eq(*test, &cond.children[1]));
        assert!(std::ptr::eq(*body, &cond.children[2]));
        assert!(std::ptr::eq(fallback.unwrap(), &cond.children[4]));
    }

    #[test]
    fn conditional_token_reader_expires_after_the_call() -> mlua::Result<()> {
        let mut cached = ConditionalTransformers::load().unwrap();
        cached.cond = cached
            .lua
            .load("return function(_, token_at) saved = token_at; return nil end")
            .call(())?;
        let call = Form::read(
            &mut Reader {
                source: "(cond test 42)",
                pos: 0,
            },
            0,
        )
        .unwrap_or_else(|error| panic!("{error}"));
        call_cond(&cached, &call)?;
        let saved: Function = cached.lua.globals().get("saved")?;
        assert!(matches!(
            saved.call::<String>(2),
            Err(mlua::Error::CallbackError { cause, .. })
                if matches!(*cause, mlua::Error::CallbackDestructed)
        ));
        Ok(())
    }

    #[test]
    fn syntax_items_share_nodes_and_keep_independent_arrays() -> mlua::Result<()> {
        let mut reader = Reader {
            source: "(cond true (f 42))",
            pos: 0,
        };
        let call = Form::read(&mut reader, 0).unwrap_or_else(|error| panic!("{error}"));
        let lua = Lua::new();
        let root = Syntax::new(call);
        let syntax = lua.create_userdata(root.clone())?;
        let first: Table = syntax.get("items")?;
        let second: Table = syntax.get("items")?;
        let body: Syntax = first.raw_get(3)?;
        assert!(Arc::ptr_eq(&body.tree, &root.tree));
        assert!(std::ptr::eq(&*body, &root.children[2]));
        assert_eq!(&reader.source[body.origin.clone()], "(f 42)");

        first.raw_set(3, Value::Nil)?;
        let retained: Syntax = second.raw_get(3)?;
        assert!(std::ptr::eq(&*retained, &*body));

        let nested: AnyUserData = second.raw_get(3)?;
        let nested_items: Table = nested.get("items")?;
        let number: Syntax = nested_items.raw_get(2)?;
        assert!(std::ptr::eq(&*number, &root.children[2].children[1]));
        assert_eq!(&reader.source[number.origin.clone()], "42");
        Ok(())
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
