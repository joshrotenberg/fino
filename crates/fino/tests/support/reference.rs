//! Builds the pages in `docs/reference` from the typed declarations in
//! `stdlib/*.luau` and the prose in `reference/*.md`. Shared by the
//! `reference` example, which writes the pages, and the `reference` test.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

use full_moon::{
    ast::{
        self, Block, Call, Expression, Field as TableField, FunctionArgs, FunctionBody, Index,
        LastStmt, Parameter, Prefix, Stmt, Suffix, Var,
        luau::{GenericDeclaration, IndexedTypeInfo, TypeFieldKey, TypeInfo},
    },
    tokenizer::{TokenReference, TokenType},
    visitors::{Visit, Visitor},
};

/// Modules whose prose is not finished. Remove a module here when every entry
/// is written. The test fails if a listed module is complete.
#[allow(dead_code, reason = "only the test reads this")]
pub const PENDING: &[&str] = &[];

pub const REGENERATE: &str = "cargo run --locked -p fino --example reference";

/// Aliases no longer than this are shown as the type they stand for.
const SHORT_ALIAS: usize = 30;
const WIDTH: usize = 90;
/// Stands for the type of a parameter that the declaration leaves out.
const UNTYPED: &str = "(no type)";
/// What `fino doc --json` prints: one JSON object on each line.
pub const RECORDS: &str = "reference.jsonl";

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn pages_dir() -> PathBuf {
    crate_dir().join("../../docs/reference")
}

pub fn read_text(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .replace("\r\n", "\n")
}

/// The page and prose file name of a module, without its extension.
pub fn slug(spec: &str) -> String {
    spec.strip_prefix("@fino/")
        .unwrap_or(spec.trim_start_matches('@'))
        .replace('/', "-")
}

/// How `fino doc` and the page title name a module.
fn title(spec: &str) -> &str {
    spec.strip_prefix("@fino/").unwrap_or(spec)
}

// Types -----------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct TypeId {
    module: String,
    name: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Ty {
    /// A builtin name, generic parameter, pack or literal, printed as written.
    Text(String),
    Ref(TypeId),
    /// A type with arguments, such as `Channel<T>`.
    Applied(Box<Ty>, Vec<Ty>),
    Array(bool, Box<Ty>),
    Table(Vec<TypeEntry>),
    Function {
        generics: String,
        params: Vec<(Option<String>, Ty)>,
        result: Box<Ty>,
    },
    Optional(Box<Ty>),
    Union(Vec<Ty>),
    Intersection(Vec<Ty>),
    Tuple(Vec<Ty>),
}

#[derive(Clone, Debug, PartialEq)]
struct TypeEntry {
    read: bool,
    key: Key,
    ty: Ty,
}

#[derive(Clone, Debug, PartialEq)]
enum Key {
    Name(String),
    Index(Ty),
}

struct TypeDef {
    name: String,
    exported: bool,
    generics: String,
    ty: Ty,
}

#[derive(Clone, Debug)]
struct Export {
    /// Empty when the module returns the function itself.
    name: String,
    /// `None` when the declaration does not state the type of a value.
    ty: Option<Ty>,
    /// The function returns a value whose type the declaration leaves out.
    result_missing: bool,
}

struct Module {
    spec: String,
    /// The `local NAME = require(...)` aliases, in source order.
    requires: Vec<(String, String)>,
    types: Vec<TypeDef>,
    exports: Vec<Export>,
}

fn name(token: &TokenReference) -> String {
    token.token().to_string()
}

fn generics_text(generics: Option<&GenericDeclaration>) -> String {
    let Some(generics) = generics else {
        return String::new();
    };
    let names: Vec<_> = generics
        .generics()
        .iter()
        .map(|parameter| parameter.parameter().to_string().trim().to_owned())
        .collect();
    format!("<{}>", names.join(", "))
}

struct Scope<'a> {
    spec: &'a str,
    requires: &'a [(String, String)],
    types: &'a BTreeSet<String>,
}

impl Scope<'_> {
    fn named(&self, token: &TokenReference) -> Ty {
        let name = name(token);
        if self.types.contains(&name) {
            Ty::Ref(TypeId {
                module: self.spec.to_owned(),
                name,
            })
        } else {
            Ty::Text(name)
        }
    }

    fn read_only(&self, access: Option<&TokenReference>) -> bool {
        access.is_some_and(|token| match name(token).as_str() {
            "read" => true,
            other => panic!("{}: unsupported access {other}", self.spec),
        })
    }

    fn ty(&self, info: &TypeInfo) -> Ty {
        match info {
            TypeInfo::Array {
                access, type_info, ..
            } => Ty::Array(
                self.read_only(access.as_ref()),
                Box::new(self.ty(type_info)),
            ),
            TypeInfo::Basic(token) => self.named(token),
            TypeInfo::String(token) | TypeInfo::Boolean(token) => Ty::Text(name(token)),
            TypeInfo::Callback {
                generics,
                arguments,
                return_type,
                ..
            } => Ty::Function {
                generics: generics_text(generics.as_ref()),
                params: arguments
                    .iter()
                    .map(|argument| {
                        (
                            argument.name().map(|(token, _)| name(token)),
                            self.ty(argument.type_info()),
                        )
                    })
                    .collect(),
                result: Box::new(self.ty(return_type)),
            },
            TypeInfo::GenericPack { name: token, .. } => Ty::Text(format!("{}...", name(token))),
            TypeInfo::Intersection(parts) => {
                Ty::Intersection(parts.types().iter().map(|ty| self.ty(ty)).collect())
            }
            TypeInfo::Union(parts) => {
                Ty::Union(parts.types().iter().map(|ty| self.ty(ty)).collect())
            }
            TypeInfo::Generic { base, generics, .. } => Ty::Applied(
                Box::new(self.named(base)),
                generics.iter().map(|ty| self.ty(ty)).collect(),
            ),
            TypeInfo::Module {
                module, type_info, ..
            } => {
                let alias = name(module);
                let (token, arguments) = match type_info.as_ref() {
                    IndexedTypeInfo::Basic(token) => (token, None),
                    IndexedTypeInfo::Generic { base, generics, .. } => (base, Some(generics)),
                    other => panic!("{}: unsupported type {other}", self.spec),
                };
                let (_, module) = self
                    .requires
                    .iter()
                    .find(|(name, _)| *name == alias)
                    .unwrap_or_else(|| panic!("{}: unknown module alias {alias}", self.spec));
                let id = Ty::Ref(TypeId {
                    module: module.clone(),
                    name: name(token),
                });
                match arguments {
                    None => id,
                    Some(arguments) => Ty::Applied(
                        Box::new(id),
                        arguments.iter().map(|ty| self.ty(ty)).collect(),
                    ),
                }
            }
            TypeInfo::Optional { base, .. } => Ty::Optional(Box::new(self.ty(base))),
            TypeInfo::Table { fields, .. } => Ty::Table(
                fields
                    .iter()
                    .map(|field| TypeEntry {
                        read: self.read_only(field.access()),
                        key: match field.key() {
                            TypeFieldKey::Name(token) => Key::Name(name(token)),
                            TypeFieldKey::IndexSignature { inner, .. } => {
                                Key::Index(self.ty(inner))
                            }
                            other => panic!("{}: unsupported key {other}", self.spec),
                        },
                        ty: self.ty(field.value()),
                    })
                    .collect(),
            ),
            TypeInfo::Tuple { types, .. } => {
                let mut types: Vec<_> = types.iter().map(|ty| self.ty(ty)).collect();
                if types.len() == 1 {
                    types.remove(0)
                } else {
                    Ty::Tuple(types)
                }
            }
            TypeInfo::Variadic { type_info, .. } => {
                Ty::Text(format!("...{}", type_info.to_string().trim()))
            }
            other => panic!("{}: unsupported type {other}", self.spec),
        }
    }

    /// A function's type, and whether it returns a value of unstated type.
    fn function(&self, body: &FunctionBody) -> (Ty, bool) {
        let params = body
            .parameters()
            .iter()
            .zip(body.type_specifiers())
            .map(|(parameter, specifier)| {
                let name = match parameter {
                    Parameter::Name(token) => name(token).trim_start_matches('_').to_owned(),
                    _ => "...".to_owned(),
                };
                let ty = specifier.map_or_else(
                    || Ty::Text(UNTYPED.to_owned()),
                    |specifier| self.ty(specifier.type_info()),
                );
                (Some(name), ty)
            })
            .collect();
        let missing = body.return_type().is_none() && returns_values(body.block());
        let result = body.return_type().map_or_else(
            || Ty::Tuple(Vec::new()),
            |specifier| self.ty(specifier.type_info()),
        );
        (
            Ty::Function {
                generics: generics_text(body.generics()),
                params,
                result: Box::new(result),
            },
            missing,
        )
    }
}

/// Whether a function body returns a value, ignoring nested functions.
fn returns_values(block: &Block) -> bool {
    #[derive(Default)]
    struct Returns {
        depth: usize,
        found: bool,
    }
    impl Visitor for Returns {
        fn visit_function_body(&mut self, _: &FunctionBody) {
            self.depth += 1;
        }
        fn visit_function_body_end(&mut self, _: &FunctionBody) {
            self.depth -= 1;
        }
        fn visit_return(&mut self, node: &ast::Return) {
            self.found |= self.depth == 0 && !node.returns().is_empty();
        }
    }
    let mut returns = Returns::default();
    block.visit(&mut returns);
    returns.found
}

fn string_literal(expression: &Expression) -> Option<String> {
    let Expression::String(token) = expression else {
        return None;
    };
    match token.token_type() {
        TokenType::StringLiteral { literal, .. } => Some(literal.to_string()),
        _ => None,
    }
}

/// The callee path and first argument of a call such as `table.freeze(x)`.
fn call(expression: &Expression) -> Option<(String, &Expression)> {
    let Expression::FunctionCall(call) = expression else {
        return None;
    };
    let Prefix::Name(prefix) = call.prefix() else {
        return None;
    };
    let mut path = name(prefix);
    let mut argument = None;
    for suffix in call.suffixes() {
        match suffix {
            Suffix::Index(Index::Dot { name: field, .. }) => {
                path = format!("{path}.{}", name(field));
            }
            Suffix::Call(Call::AnonymousCall(arguments)) => {
                let FunctionArgs::Parentheses { arguments, .. } = arguments.as_ref() else {
                    return None;
                };
                argument = arguments.iter().next();
            }
            _ => return None,
        }
    }
    Some((path, argument?))
}

fn required(expression: &Expression) -> Option<String> {
    let (path, argument) = call(expression)?;
    if path != "require" {
        return None;
    }
    string_literal(argument)
}

enum Local {
    Function(Box<FunctionBody>),
    Value(Option<Box<TypeInfo>>, Box<Expression>),
}

/// The names in `Module::named` and the source each one loads.
pub fn sources(registry: &str) -> Vec<(String, String)> {
    let variants: BTreeSet<&str> = registry
        .split_once("enum Module {")
        .and_then(|(_, rest)| rest.split_once('}'))
        .expect("src/stdlib.rs: enum Module")
        .0
        .lines()
        .map(|line| line.trim().trim_end_matches(','))
        .filter(|line| !line.is_empty() && !line.starts_with(['#', '/']))
        .collect();
    let mut names = Vec::new();
    let mut sources = BTreeMap::new();
    for line in registry.lines().map(str::trim) {
        if let Some((spec, variant)) = line
            .strip_prefix('"')
            .and_then(|line| line.strip_suffix("),"))
            .and_then(|line| line.split_once("\" => Some(Self::"))
        {
            names.push((spec.to_owned(), variant.to_owned()));
        } else if let Some((variant, source)) = line
            .strip_prefix("Self::")
            .and_then(|line| line.strip_suffix(','))
            .and_then(|line| line.split_once(" => "))
        {
            if let Some(file) = source
                .strip_prefix("include_str!(\"../")
                .and_then(|file| file.strip_suffix("\")"))
            {
                sources.insert(variant.to_owned(), read_text(&crate_dir().join(file)));
            } else if source.starts_with("\"return ") {
                sources.insert(variant.to_owned(), source.trim_matches('"').to_owned());
            }
        }
    }
    let found: BTreeSet<&str> = names.iter().map(|(_, variant)| variant.as_str()).collect();
    assert!(
        found == variants,
        "src/stdlib.rs: Module::named and enum Module differ, or an entry is not on one line: {:?}",
        found.symmetric_difference(&variants).collect::<Vec<_>>()
    );
    names
        .into_iter()
        .map(|(spec, variant)| {
            let source = sources
                .remove(&variant)
                .unwrap_or_else(|| panic!("src/stdlib.rs: no source found for {spec}"));
            (spec, source)
        })
        .collect()
}

struct Declarations {
    modules: BTreeMap<String, Module>,
}

impl Declarations {
    fn load() -> Self {
        let mut waiting = sources(&read_text(&crate_dir().join("src/stdlib.rs")));
        let mut declarations = Self {
            modules: BTreeMap::new(),
        };
        // A module can export a function from a module it requires.
        while !waiting.is_empty() {
            let before = waiting.len();
            waiting.retain(|(spec, source)| {
                let Some(module) = parse_module(&declarations, spec, source) else {
                    return true;
                };
                declarations.modules.insert(spec.clone(), module);
                false
            });
            assert!(waiting.len() < before, "stdlib modules require each other");
        }
        declarations
    }

    fn definition(&self, id: &TypeId) -> &TypeDef {
        self.modules
            .get(&id.module)
            .and_then(|module| module.types.iter().find(|def| def.name == id.name))
            .unwrap_or_else(|| panic!("{} has no type {}", id.module, id.name))
    }

    /// Follow `export type X = other.X` to the declaration it names.
    fn canonical(&self, id: &TypeId) -> TypeId {
        match &self.definition(id).ty {
            Ty::Ref(next) => self.canonical(next),
            // `export type Channel<T> = types.Channel<T>`, but not a type that
            // fills in the parameter, such as `types.Channel<string>`.
            Ty::Applied(base, arguments) => {
                let arguments: Vec<_> = arguments
                    .iter()
                    .map(|ty| ty.text(&|id| id.name.clone()))
                    .collect();
                match &**base {
                    Ty::Ref(next)
                        if self.definition(id).generics
                            == format!("<{}>", arguments.join(", ")) =>
                    {
                        self.canonical(next)
                    }
                    _ => id.clone(),
                }
            }
            _ => id.clone(),
        }
    }

    fn mentions(&self, ty: &Ty, target: &TypeId, seen: &mut BTreeSet<TypeId>) -> bool {
        let mut found = false;
        walk(ty, &mut |id| {
            let id = self.canonical(id);
            found |= id == *target
                || (seen.insert(id.clone())
                    && self.mentions(&self.definition(&id).ty, target, seen));
        });
        found
    }

    /// Whether a reference is shown as the type it stands for.
    fn is_inlined(&self, id: &TypeId) -> bool {
        let def = self.definition(id);
        if !def.generics.is_empty() || self.mentions(&def.ty, id, &mut BTreeSet::new()) {
            return false;
        }
        if !def.exported {
            return true;
        }
        let mut named_fields = false;
        visit(&def.ty, &mut |ty| {
            named_fields |= matches!(ty, Ty::Table(entries)
                if entries.iter().any(|entry| matches!(entry.key, Key::Name(_))));
        });
        !named_fields
            && !is_context(id)
            && self.expand(&def.ty).text(&|id| id.name.clone()).len() <= SHORT_ALIAS
    }

    /// Replace inlined aliases and canonicalize the other references.
    fn expand(&self, ty: &Ty) -> Ty {
        map(ty, &|id| {
            let id = self.canonical(id);
            if self.is_inlined(&id) {
                self.expand(&self.definition(&id).ty)
            } else {
                Ty::Ref(id)
            }
        })
    }

    /// The module whose page describes a type or helper module: `@fino/fs`
    /// for `@fino/fs-types` and `@fino/fs-walk`.
    fn owner<'a>(&'a self, spec: &'a str) -> &'a str {
        spec.match_indices('-')
            .map(|(at, _)| &spec[..at])
            .find(|parent| self.modules.contains_key(*parent))
            .unwrap_or(spec)
    }
}

fn is_context(id: &TypeId) -> bool {
    id.name.ends_with("Context")
}

/// `None` while a module that this one re-exports from is not parsed yet.
fn parse_module(declarations: &Declarations, spec: &str, source: &str) -> Option<Module> {
    let ast = full_moon::parse_fallible(source, full_moon::LuaVersion::luau())
        .into_result()
        .unwrap_or_else(|errors| panic!("{spec}: {errors:?}"));
    let mut locals: BTreeMap<String, Local> = BTreeMap::new();
    let mut requires = Vec::new();
    let mut declared = Vec::new();
    for statement in ast.nodes().stmts() {
        match statement {
            Stmt::LocalFunction(function) => {
                locals.insert(
                    name(function.name()),
                    Local::Function(Box::new(function.body().clone())),
                );
            }
            Stmt::LocalAssignment(assignment) => {
                for ((token, specifier), value) in assignment
                    .names()
                    .iter()
                    .zip(assignment.type_specifiers())
                    .zip(assignment.expressions())
                {
                    if let Some(module) = required(value) {
                        requires.push((name(token), module));
                    } else {
                        locals.insert(
                            name(token),
                            Local::Value(
                                specifier.map(|specifier| Box::new(specifier.type_info().clone())),
                                Box::new(value.clone()),
                            ),
                        );
                    }
                }
            }
            Stmt::TypeDeclaration(declaration) => declared.push((false, declaration.as_ref())),
            Stmt::ExportedTypeDeclaration(declaration) => {
                declared.push((true, declaration.type_declaration()));
            }
            _ => {}
        }
    }
    let names = declared
        .iter()
        .map(|(_, declaration)| name(declaration.type_name()))
        .collect();
    let scope = Scope {
        spec,
        requires: &requires,
        types: &names,
    };
    let types: Vec<_> = declared
        .iter()
        .map(|(exported, declaration)| TypeDef {
            name: name(declaration.type_name()),
            exported: *exported,
            generics: generics_text(declaration.generics()),
            ty: scope.ty(declaration.type_definition()),
        })
        .collect();

    let exporter = Exporter {
        declarations,
        scope: &scope,
        locals: &locals,
    };
    let Some(LastStmt::Return(node)) = ast.nodes().last_stmt() else {
        panic!("{spec}: the module returns nothing");
    };
    let mut result = node.returns().iter().next().expect("a returned value");
    while let Some((path, argument)) = call(result)
        && path == "table.freeze"
    {
        result = argument;
    }
    let mut exports = Vec::new();
    match result {
        Expression::TableConstructor(table) => {
            for field in table.fields() {
                let TableField::NameKey { key, value, .. } = field else {
                    panic!("{spec}: unsupported export {field}");
                };
                let (ty, result_missing) = exporter.value(value)?;
                exports.push(Export {
                    name: name(key),
                    ty,
                    result_missing,
                });
            }
        }
        Expression::TypeAssertion { type_assertion, .. } => {
            let Ty::Ref(id) = scope.ty(type_assertion.cast_to()) else {
                panic!("{spec}: the module cast must name a table type");
            };
            let Some(Ty::Table(entries)) = types
                .iter()
                .find(|def| def.name == id.name)
                .map(|def| def.ty.clone())
            else {
                panic!("{spec}: {} must be a table type", id.name);
            };
            for entry in entries {
                let Key::Name(name) = entry.key else {
                    panic!("{spec}: unsupported export key");
                };
                exports.push(Export {
                    name,
                    ty: Some(entry.ty),
                    result_missing: false,
                });
            }
        }
        // A module that is one function, or a view of another module.
        other => {
            let (ty, result_missing) = exporter.value(other)?;
            exports.push(Export {
                name: String::new(),
                ty,
                result_missing,
            });
        }
    }
    Some(Module {
        spec: spec.to_owned(),
        requires,
        types,
        exports,
    })
}

struct Exporter<'a> {
    declarations: &'a Declarations,
    scope: &'a Scope<'a>,
    locals: &'a BTreeMap<String, Local>,
}

impl Exporter<'_> {
    /// The type of an exported expression and whether its result type is
    /// missing. `None` means a required module has not been parsed yet.
    fn value(&self, expression: &Expression) -> Option<(Option<Ty>, bool)> {
        match expression {
            Expression::Function(function) => {
                let (ty, missing) = self.scope.function(function.body());
                Some((Some(ty), missing))
            }
            Expression::TypeAssertion { type_assertion, .. } => {
                Some((Some(self.scope.ty(type_assertion.cast_to())), false))
            }
            Expression::Var(Var::Name(token)) => {
                let name = name(token);
                match self.locals.get(&name) {
                    Some(Local::Function(body)) => {
                        let (ty, missing) = self.scope.function(body);
                        Some((Some(ty), missing))
                    }
                    Some(Local::Value(Some(ty), _)) => Some((Some(self.scope.ty(ty)), false)),
                    Some(Local::Value(None, value)) => self.value(value),
                    None => self.reexport(&name, ""),
                }
            }
            Expression::Var(Var::Expression(path)) => {
                let Prefix::Name(prefix) = path.prefix() else {
                    return Some((None, false));
                };
                let suffixes: Vec<_> = path.suffixes().collect();
                let [Suffix::Index(Index::Dot { name: field, .. })] = suffixes.as_slice() else {
                    return Some((None, false));
                };
                self.reexport(&name(prefix), &name(field))
            }
            _ => Some((None, false)),
        }
    }

    fn reexport(&self, alias: &str, export: &str) -> Option<(Option<Ty>, bool)> {
        let Some((_, module)) = self.scope.requires.iter().find(|(name, _)| name == alias) else {
            return Some((None, false));
        };
        let module = self.declarations.modules.get(module)?;
        let export = module
            .exports
            .iter()
            .find(|candidate| candidate.name == export)
            .unwrap_or_else(|| panic!("{} does not export {export}", module.spec));
        Some((export.ty.clone(), export.result_missing))
    }
}

/// Call `f` on every type nested in `ty`, in source order.
fn visit(ty: &Ty, f: &mut dyn FnMut(&Ty)) {
    f(ty);
    match ty {
        Ty::Text(_) | Ty::Ref(_) => {}
        Ty::Array(_, inner) | Ty::Optional(inner) => visit(inner, f),
        Ty::Applied(base, arguments) => {
            visit(base, f);
            for ty in arguments {
                visit(ty, f);
            }
        }
        Ty::Table(entries) => {
            for entry in entries {
                if let Key::Index(key) = &entry.key {
                    visit(key, f);
                }
                visit(&entry.ty, f);
            }
        }
        Ty::Function { params, result, .. } => {
            for (_, param) in params {
                visit(param, f);
            }
            visit(result, f);
        }
        Ty::Union(types) | Ty::Intersection(types) | Ty::Tuple(types) => {
            for ty in types {
                visit(ty, f);
            }
        }
    }
}

fn walk(ty: &Ty, f: &mut dyn FnMut(&TypeId)) {
    visit(ty, &mut |ty| {
        if let Ty::Ref(id) = ty {
            f(id);
        }
    });
}

fn map(ty: &Ty, f: &dyn Fn(&TypeId) -> Ty) -> Ty {
    let all = |types: &[Ty]| types.iter().map(|ty| map(ty, f)).collect();
    match ty {
        Ty::Text(text) => Ty::Text(text.clone()),
        Ty::Ref(id) => f(id),
        Ty::Applied(base, arguments) => Ty::Applied(Box::new(map(base, f)), all(arguments)),
        Ty::Array(read, inner) => Ty::Array(*read, Box::new(map(inner, f))),
        Ty::Optional(inner) => match map(inner, f) {
            // An inlined alias can be optional already.
            Ty::Optional(inner) => Ty::Optional(inner),
            inner => Ty::Optional(Box::new(inner)),
        },
        Ty::Table(entries) => Ty::Table(
            entries
                .iter()
                .map(|entry| TypeEntry {
                    read: entry.read,
                    key: match &entry.key {
                        Key::Name(name) => Key::Name(name.clone()),
                        Key::Index(key) => Key::Index(map(key, f)),
                    },
                    ty: map(&entry.ty, f),
                })
                .collect(),
        ),
        Ty::Function {
            generics,
            params,
            result,
        } => Ty::Function {
            generics: generics.clone(),
            params: params
                .iter()
                .map(|(name, ty)| (name.clone(), map(ty, f)))
                .collect(),
            result: Box::new(map(result, f)),
        },
        Ty::Union(types) => Ty::Union(all(types)),
        Ty::Intersection(types) => Ty::Intersection(all(types)),
        Ty::Tuple(types) => Ty::Tuple(all(types)),
    }
}

type Label<'a> = &'a dyn Fn(&TypeId) -> String;

impl Ty {
    /// Print on one line, naming references with `label`.
    fn text(&self, label: Label) -> String {
        let join = |types: &[Ty], separator: &str| {
            let types: Vec<_> = types.iter().map(|ty| ty.grouped(label)).collect();
            types.join(separator)
        };
        match self {
            Ty::Text(text) => text.clone(),
            Ty::Ref(id) => label(id),
            Ty::Applied(base, arguments) => {
                let arguments: Vec<_> = arguments.iter().map(|ty| ty.text(label)).collect();
                format!("{}<{}>", base.text(label), arguments.join(", "))
            }
            Ty::Array(true, inner) => format!("{{read {}}}", inner.text(label)),
            Ty::Array(false, inner) => format!("{{{}}}", inner.text(label)),
            Ty::Optional(inner) => format!("{}?", inner.grouped(label)),
            Ty::Table(entries) => {
                let entries: Vec<_> = entries
                    .iter()
                    .map(|entry| entry.prefix(label) + &entry.ty.text(label))
                    .collect();
                format!("{{{}}}", entries.join(", "))
            }
            Ty::Function {
                generics,
                params,
                result,
            } => {
                let params: Vec<_> = params
                    .iter()
                    .map(|(name, ty)| match name {
                        Some(name) => format!("{name}: {}", ty.text(label)),
                        None => ty.text(label),
                    })
                    .collect();
                format!(
                    "{generics}({}) -> {}",
                    params.join(", "),
                    result.result_text(label)
                )
            }
            Ty::Union(types) => join(types, " | "),
            Ty::Intersection(types) => join(types, " & "),
            Ty::Tuple(types) => {
                let types: Vec<_> = types.iter().map(|ty| ty.text(label)).collect();
                format!("({})", types.join(", "))
            }
        }
    }

    fn grouped(&self, label: Label) -> String {
        match self {
            Ty::Function { .. } | Ty::Union(_) | Ty::Intersection(_) => {
                format!("({})", self.text(label))
            }
            _ => self.text(label),
        }
    }

    fn result_text(&self, label: Label) -> String {
        match self {
            Ty::Function { .. } => self.grouped(label),
            _ => self.text(label),
        }
    }

    /// Print over several lines when one line would be too wide.
    fn block(&self, label: Label, indent: usize, used: usize) -> String {
        let line = self.text(label);
        if indent + used + line.len() <= WIDTH {
            return line;
        }
        let pad = " ".repeat(indent + 4);
        match self {
            Ty::Table(entries) => {
                let mut out = String::from("{\n");
                for entry in entries {
                    let prefix = entry.prefix(label);
                    let ty = entry.ty.block(label, indent + 4, prefix.len() + 1);
                    out.push_str(&format!("{pad}{prefix}{ty},\n"));
                }
                out + &" ".repeat(indent) + "}"
            }
            Ty::Union(types) | Ty::Intersection(types) => {
                let sign = if matches!(self, Ty::Union(_)) {
                    '|'
                } else {
                    '&'
                };
                let mut out = String::new();
                for ty in types {
                    let text = match ty {
                        Ty::Table(_) => ty.block(label, indent + 4, 2),
                        _ => ty.grouped(label),
                    };
                    out.push_str(&format!("\n{pad}{sign} {text}"));
                }
                out
            }
            Ty::Optional(inner) if matches!(**inner, Ty::Table(_)) => {
                inner.block(label, indent, used + 1) + "?"
            }
            _ => line,
        }
    }
}

impl TypeEntry {
    fn prefix(&self, label: Label) -> String {
        let read = if self.read { "read " } else { "" };
        match &self.key {
            Key::Name(name) => format!("{read}{name}: "),
            Key::Index(key) => format!("{read}[{}]: ", key.text(label)),
        }
    }
}

// Prose -----------------------------------------------------------------

/// One `## name` section of `reference/<module>.md`.
#[derive(Clone, Debug, Default)]
struct Section {
    /// Parameter names from a heading such as `## decode(text)`.
    params: Option<Vec<String>>,
    /// The kind and type from `<!-- returns: T -->` or `<!-- type: T -->`.
    stated: Option<(String, String)>,
    /// Everything before the member list.
    body: Vec<Part>,
    members: Vec<Member>,
    /// Everything after the member list.
    rest: Vec<Part>,
}

#[derive(Clone, Debug)]
struct Member {
    name: String,
    params: Option<Vec<String>>,
    text: String,
}

#[derive(Clone, Debug)]
enum Part {
    Prose(String),
    Fence(Fence),
}

#[derive(Clone, Debug)]
struct Fence {
    language: String,
    /// `key`, `key=value` or `key="two words"` after the language.
    attributes: BTreeMap<String, String>,
    text: String,
}

impl Fence {
    fn get(&self, key: &str) -> Option<&str> {
        self.attributes.get(key).map(String::as_str)
    }

    fn list(&self, key: &str, separator: char) -> Vec<String> {
        self.get(key)
            .unwrap_or_default()
            .split(separator)
            .filter(|item| !item.is_empty())
            .map(str::to_owned)
            .collect()
    }
}

#[derive(Default)]
struct Prose {
    internal: bool,
    problems: Vec<String>,
    intro: Vec<Part>,
    sections: Vec<(String, Section)>,
}

/// An example with everything a test needs to run it.
#[derive(Debug)]
#[allow(dead_code, reason = "the generator does not run examples")]
pub struct Example {
    /// Such as `process.run` or `process.type Child`.
    pub name: String,
    pub module: String,
    pub source: String,
    pub args: Vec<String>,
    /// The exit status that the script must end with.
    pub status: u8,
    pub files: Vec<(String, String)>,
    pub stdin: String,
    pub stdout: String,
    pub stderr: String,
    pub features: Vec<String>,
    /// Empty means every platform.
    pub platforms: Vec<String>,
    /// Why the test suite cannot run it.
    pub not_run: Option<String>,
}

fn split_call(text: &str) -> (String, Option<Vec<String>>) {
    let Some((name, params)) = text.strip_suffix(')').and_then(|text| text.split_once('(')) else {
        return (text.to_owned(), None);
    };
    let params = params
        .split(',')
        .map(|param| param.trim().to_owned())
        .filter(|param| !param.is_empty())
        .collect();
    (name.to_owned(), Some(params))
}

fn attributes(info: &str, file: &str) -> BTreeMap<String, String> {
    let mut rest = info.trim();
    let mut result = BTreeMap::new();
    while !rest.is_empty() {
        let end = rest.find([' ', '=']).unwrap_or(rest.len());
        let key = rest[..end].to_owned();
        rest = &rest[end..];
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            (value, rest) = match after.strip_prefix('"') {
                Some(quoted) => quoted
                    .split_once('"')
                    .unwrap_or_else(|| panic!("{file}: unclosed quote in {info:?}")),
                None => after.split_once(' ').unwrap_or((after, "")),
            };
        }
        let known = [
            "file",
            "stdin",
            "stderr",
            "args",
            "status",
            "features",
            "platforms",
            "reason",
            "no-run",
        ];
        assert!(
            known.contains(&key.as_str()),
            "{file}: unknown example attribute {key:?}"
        );
        result.insert(key, value.to_owned());
        rest = rest.trim_start();
    }
    result
}

/// Whether Markdown shows a line as code, or as raw text, that is not in a
/// block which `parse_prose` reads. The tests would not see it.
fn hidden_code(line: &str) -> bool {
    let content = line.trim_start_matches(|c: char| {
        c.is_ascii_whitespace() || c.is_ascii_digit() || "-+*>.)".contains(c)
    });
    line.starts_with("    ")
        || line.contains('\t')
        || ["```", "~~~", "<pre", "<code"]
            .iter()
            .any(|start| content.starts_with(start))
}

fn parse_prose(file: &str, text: &str) -> Prose {
    let mut prose = Prose::default();
    let hidden = |line: &str| {
        format!("{file}: write code as a ```luau or ```text block that is not indented: {line}")
    };
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        if line.is_empty() {
            continue;
        }
        if line == "<!-- internal -->" {
            prose.internal = true;
            continue;
        }
        if let Some(heading) = line.strip_prefix("## ") {
            let (name, params) = split_call(heading);
            assert!(
                prose.sections.iter().all(|(other, _)| *other != name),
                "{file}: {name} is described twice"
            );
            let section = Section {
                params,
                ..Section::default()
            };
            prose.sections.push((name, section));
            continue;
        }
        assert!(
            !line.starts_with('#'),
            "{file}: use only `## name` headings: {line}"
        );
        if let Some(directive) = line
            .strip_prefix("<!-- ")
            .and_then(|line| line.strip_suffix(" -->"))
        {
            let (kind, ty) = directive
                .split_once(": ")
                .filter(|(kind, _)| ["returns", "type"].contains(kind))
                .unwrap_or_else(|| panic!("{file}: unknown directive {line}"));
            let (_, section) = prose
                .sections
                .last_mut()
                .unwrap_or_else(|| panic!("{file}: {line} must follow a heading"));
            section.stated = Some((kind.to_owned(), ty.to_owned()));
            continue;
        }
        let part = if let Some(info) = line.strip_prefix("```") {
            let (language, info) = info.split_once(' ').unwrap_or((info, ""));
            let mut text = String::new();
            loop {
                match lines.next() {
                    Some("```") => break,
                    Some(line) => {
                        text.push_str(line);
                        text.push('\n');
                    }
                    None => panic!("{file}: unclosed code block"),
                }
            }
            Part::Fence(Fence {
                language: language.to_owned(),
                attributes: attributes(info, file),
                text,
            })
        } else {
            if hidden_code(line) {
                prose.problems.push(hidden(line));
            }
            let in_type = prose
                .sections
                .last()
                .is_some_and(|(name, _)| name.starts_with("type "));
            let is_member = in_type && line.starts_with("- `");
            let mut paragraph = line.to_owned();
            while let Some(next) = lines.next_if(|next| {
                !next.is_empty()
                    && !next.starts_with("```")
                    && !next.starts_with("## ")
                    && !(is_member && next.starts_with("- "))
            }) {
                if hidden_code(next) {
                    prose.problems.push(hidden(next));
                }
                if is_member {
                    paragraph.push(' ');
                    paragraph.push_str(next.trim_start());
                } else {
                    paragraph.push('\n');
                    paragraph.push_str(next);
                }
            }
            if is_member {
                let (name, text) = paragraph[3..]
                    .split_once("`: ")
                    .unwrap_or_else(|| panic!("{file}: write members as - `name`: text: {line}"));
                let (name, params) = split_call(name);
                let (_, section) = prose.sections.last_mut().expect("a type section");
                assert!(
                    section.rest.is_empty(),
                    "{file}: keep the member list together: {line}"
                );
                section.members.push(Member {
                    name,
                    params,
                    text: text.to_owned(),
                });
                continue;
            }
            Part::Prose(paragraph)
        };
        match prose.sections.last_mut() {
            None => prose.intro.push(part),
            Some((_, section)) if section.members.is_empty() => section.body.push(part),
            Some((_, section)) => section.rest.push(part),
        }
    }
    prose
}

fn examples(module: &str, name: &str, parts: &[Part], problems: &mut Vec<String>) -> Vec<Example> {
    let place = if name.is_empty() {
        title(module).to_owned()
    } else {
        format!("{}.{name}", title(module))
    };
    let mut examples: Vec<Example> = Vec::new();
    let mut files = Vec::new();
    let mut stdin = String::new();
    // Whether the last example still needs its output block.
    let mut open = false;
    let no_output = format!("{place}: an example has no ```text output block");
    for part in parts {
        let Part::Fence(fence) = part else {
            continue;
        };
        // Anything else would be shown to the reader without a test.
        let allowed: &[&str] = match fence.language.as_str() {
            "luau" => &[
                "args",
                "status",
                "features",
                "platforms",
                "reason",
                "no-run",
            ],
            "text" => &["file", "stdin", "stderr"],
            other => {
                problems.push(format!(
                    "{place}: use a ```luau or ```text block, not ```{other}"
                ));
                continue;
            }
        };
        if fence.get("platforms").is_some()
            != fence.get("reason").is_some_and(|why| !why.is_empty())
        {
            problems.push(format!(
                "{place}: an example for some platforms needs reason=\"...\", and no other example does"
            ));
        }
        if let Some(key) = fence
            .attributes
            .keys()
            .find(|key| !allowed.contains(&key.as_str()))
        {
            problems.push(format!(
                "{place}: a ```{} block takes no {key}",
                fence.language
            ));
        }
        if let Some(path) = fence.get("file") {
            files.push((path.to_owned(), fence.text.clone()));
        } else if fence.get("stdin").is_some() {
            stdin = fence.text.clone();
        } else if fence.language == "luau" {
            if open {
                problems.push(no_output.clone());
            }
            if !fence.text.starts_with("--!strict\n") {
                problems.push(format!("{place}: start each example with --!strict"));
            }
            let not_run = fence.get("no-run").map(str::to_owned);
            if not_run.as_deref() == Some("") {
                problems.push(format!("{place}: no-run needs a reason"));
            }
            let status = match fence.get("status").map(str::parse) {
                None => 0,
                Some(Ok(status)) if status != 0 => status,
                _ => {
                    problems.push(format!("{place}: status must be from 1 to 255"));
                    0
                }
            };
            open = not_run.is_none();
            examples.push(Example {
                name: place.clone(),
                module: module.to_owned(),
                source: fence.text.clone(),
                args: fence.list("args", ' '),
                status,
                files: std::mem::take(&mut files),
                stdin: std::mem::take(&mut stdin),
                stdout: String::new(),
                stderr: String::new(),
                features: fence.list("features", ','),
                platforms: fence.list("platforms", ','),
                not_run,
            });
        } else if fence.language == "text" {
            match examples.last_mut() {
                Some(example) if fence.get("stderr").is_some() => {
                    example.stderr = fence.text.clone();
                }
                Some(example) if example.stdout.is_empty() => {
                    example.stdout = fence.text.clone();
                    open = false;
                }
                _ => problems.push(format!(
                    "{place}: a ```text block must follow the example it belongs to"
                )),
            }
        }
    }
    if open {
        problems.push(no_output);
    }
    if !files.is_empty() || !stdin.is_empty() {
        problems.push(format!(
            "{place}: an input block must come before the example that uses it"
        ));
    }
    examples
}

/// The examples in prose that has no headings, and the mistakes in them.
pub fn examples_in(name: &str, text: &str) -> (Vec<Example>, Vec<String>) {
    let mut prose = parse_prose(name, text);
    let mut problems = std::mem::take(&mut prose.problems);
    let examples = examples(name, "", &prose.intro, &mut problems);
    (examples, problems)
}

// Pages -----------------------------------------------------------------

/// A script that proves something a page says about types.
#[derive(Debug)]
#[allow(dead_code, reason = "the generator does not run the checker")]
pub struct Stated {
    pub name: String,
    pub source: String,
    /// Whether `fino check` must accept the script or refuse it.
    pub accepted: bool,
}

/// Scripts that hold only when `text` is the type of `export`, or the result
/// type of a function with `params` parameters. Assignment in one direction
/// accepts a type that is too wide, and in the other one that is too narrow.
/// The checker accepts `any` everywhere, so the last script must fail.
pub fn stated_checks(
    name: &str,
    spec: &str,
    requires: &[(String, String)],
    export: &str,
    params: Option<usize>,
    text: &str,
) -> Result<Vec<Stated>, String> {
    if let Some(word) = text
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .find(|word| ["any", "unknown"].contains(word))
    {
        return Err(format!(
            "{name}: state the exact type, `{word}` tells the reader nothing"
        ));
    }
    let mut head = String::from("--!strict\n");
    for (alias, spec) in requires {
        head.push_str(&format!("local {alias} = require(\"{spec}\")\n"));
    }
    head.push_str(&format!("local documented = require(\"{spec}\")\n"));
    // An `any` parameter would silence a mismatch in the result.
    let whole = |result: &str| match params {
        Some(count) => format!("({}) -> ({result})", vec!["never"; count].join(", ")),
        None => result.to_owned(),
    };
    let assign = |ty: &str| {
        format!(
            "{head}local stated: {} = documented.{export}\nreturn {{stated = stated}}\n",
            whole(ty)
        )
    };
    let value = match params {
        Some(count) => {
            let names: Vec<_> = (1..=count).map(|index| format!("_{index}")).collect();
            format!(
                "function({}): {text}\n    return result()\nend",
                names.join(", ")
            )
        }
        None => "result()".to_owned(),
    };
    let reverse = format!(
        "{head}local function result(): {text}\n    return error(\"not called\")\nend\nlocal reverse: typeof(documented.{export}) = {value}\nreturn {{reverse = reverse}}\n"
    );
    Ok([
        (assign(text), true),
        (reverse, true),
        (assign("never"), false),
    ]
    .into_iter()
    .map(|(source, accepted)| Stated {
        name: name.to_owned(),
        source,
        accepted,
    })
    .collect())
}

#[derive(Default)]
#[allow(dead_code, reason = "the test and the generator use different parts")]
pub struct Reference {
    /// File name under `docs/reference` and contents.
    pub pages: BTreeMap<String, String>,
    pub modules: Vec<String>,
    /// What is not described yet, by module.
    pub missing: BTreeMap<String, Vec<String>>,
    /// Mistakes that are never acceptable.
    pub problems: Vec<String>,
    pub examples: Vec<Example>,
    pub stated: Vec<Stated>,
    /// The lines of `RECORDS`, in page order.
    pub records: Vec<Value>,
}

fn first_sentence(text: &str) -> String {
    let text = text.replace('\n', " ");
    match text.find(". ") {
        Some(end) => text[..=end].to_owned(),
        None => text,
    }
}

/// Text for a JSON record: one line, with `text` in place of `[text](target)`.
fn plain(text: &str) -> String {
    let link = regex::Regex::new(r"\[([^\]]*)\]\([^)]*\)").expect("a valid pattern");
    link.replace_all(&text.replace('\n', " "), "$1")
        .into_owned()
}

fn first_prose(parts: &[Part]) -> Option<&str> {
    parts.iter().find_map(|part| match part {
        Part::Prose(text) => Some(text.as_str()),
        Part::Fence(_) => None,
    })
}

fn caption(fence: &Fence) -> String {
    if let Some(path) = fence.get("file") {
        return format!("File `{path}`:");
    }
    if fence.get("stdin").is_some() {
        return "Standard input:".to_owned();
    }
    if fence.language == "text" {
        return if fence.get("stderr").is_some() {
            "Standard error:"
        } else {
            "Output:"
        }
        .to_owned();
    }
    if fence.language != "luau" {
        return String::new();
    }
    let mut notes = Vec::new();
    let platforms: Vec<_> = fence
        .list("platforms", ',')
        .iter()
        .map(|platform| match platform.as_str() {
            "unix" => "Unix",
            "linux" => "Linux",
            "macos" => "macOS",
            "windows" => "Windows",
            other => panic!("unknown platform {other:?}"),
        })
        .collect();
    if !platforms.is_empty() {
        let reason = fence.get("reason").unwrap_or_default();
        notes.push(format!(
            "{} only, because {reason}",
            platforms.join(" and ")
        ));
    }
    for feature in fence.list("features", ',') {
        notes.push(match feature.as_str() {
            "mcp" => {
                "needs a build with the `mcp` feature, run with `fino --mcp example.luau`".into()
            }
            feature => format!("needs a build with the `{feature}` feature"),
        });
    }
    if let Some(args) = fence.get("args") {
        notes.push(format!("run with the arguments `{args}`"));
    }
    if let Some(status) = fence.get("status") {
        notes.push(format!("ends with exit status {status}"));
    }
    if let Some(reason) = fence.get("no-run") {
        notes.push(format!("not run by the test suite: {reason}"));
    }
    if notes.is_empty() {
        "Example:".to_owned()
    } else {
        format!("Example ({}):", notes.join("; "))
    }
}

fn render(parts: &[Part]) -> String {
    let mut out = String::new();
    for part in parts {
        match part {
            Part::Prose(text) => out.push_str(&format!("{text}\n\n")),
            Part::Fence(fence) => {
                let caption = caption(fence);
                if !caption.is_empty() {
                    out.push_str(&format!("{caption}\n\n"));
                }
                out.push_str(&format!("```{}\n{}```\n\n", fence.language, fence.text));
            }
        }
    }
    out
}

fn anchor(heading: &str) -> String {
    heading
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_ascii_alphanumeric() || c == '_' || c == '-' => Some(c.to_ascii_lowercase()),
            _ => None,
        })
        .collect()
}

struct Builder<'a> {
    declarations: &'a Declarations,
    module: &'a Module,
    prose: &'a Prose,
    /// The variable name that examples give the module.
    alias: String,
    missing: Vec<String>,
    problems: Vec<String>,
    stated: Vec<Stated>,
    /// The JSON form of the exports and types on the page.
    records: Vec<Value>,
}

impl Builder<'_> {
    fn id(&self, def: &TypeDef) -> TypeId {
        self.declarations.canonical(&TypeId {
            module: self.module.spec.clone(),
            name: def.name.clone(),
        })
    }

    /// The definition of a type with short aliases written out.
    fn definition(&self, id: &TypeId) -> Ty {
        self.declarations
            .expand(&self.declarations.definition(id).ty)
    }

    fn is_family(&self, id: &TypeId) -> bool {
        id.module == self.module.spec || self.declarations.owner(&id.module) == self.module.spec
    }

    /// How this page names a type.
    fn label(&self, id: &TypeId) -> String {
        if !self.is_family(id) {
            let owner = self.declarations.owner(&id.module);
            return format!("{}.{}", title(owner), id.name);
        }
        // A helper module can reuse a name, as `fs-walk.Entry` does.
        let types = format!("{}-types", self.module.spec);
        let shadowed = id.module != types
            && id.module != self.module.spec
            && self
                .declarations
                .modules
                .get(&types)
                .is_some_and(|module| module.types.iter().any(|def| def.name == id.name));
        if shadowed {
            format!("{}.{}", title(&id.module), id.name)
        } else {
            id.name.clone()
        }
    }

    fn signature(
        &self,
        path: &str,
        generics: &str,
        params: &[(String, Ty)],
        result: &Ty,
    ) -> String {
        let label = |id: &TypeId| self.label(id);
        let params: Vec<_> = params
            .iter()
            .map(|(name, ty)| format!("{name}: {}", ty.text(&label)))
            .collect();
        format!(
            "{path}{generics}({}): {}",
            params.join(", "),
            result.result_text(&label)
        )
    }

    /// The name that `fino doc` finds a type under.
    fn lookup_name(&self, id: &TypeId) -> String {
        let label = self.label(id);
        if self.is_family(id) {
            format!("{}.{label}", title(&self.module.spec))
        } else {
            label
        }
    }

    /// The types to look up after reading `types`. A script gets the value of
    /// a context type from `host.arguments`, so those are left out.
    fn lookup_names<'t>(&self, types: impl Iterator<Item = &'t Ty>) -> Vec<String> {
        let mut names = Vec::new();
        for ty in types {
            walk(ty, &mut |id| {
                let name = self.lookup_name(id);
                if !is_context(id) && !names.contains(&name) {
                    names.push(name);
                }
            });
        }
        names
    }

    /// The type of a value, field or parameter and whether it can be `nil`.
    fn type_record(&self, ty: &Ty) -> (String, bool) {
        let nil = Ty::Text("nil".to_owned());
        let optional = match ty {
            Ty::Optional(_) => true,
            Ty::Union(types) => types.contains(&nil),
            _ => *ty == nil,
        };
        (ty.text(&|id| self.label(id)), optional)
    }

    fn params_record(&self, params: &[(String, Ty)]) -> Vec<Value> {
        params
            .iter()
            .map(|(name, ty)| {
                let (ty, optional) = self.type_record(ty);
                json!({"name": name, "type": ty, "optional": optional})
            })
            .collect()
    }

    fn section(&self, name: &str) -> Option<&Section> {
        self.prose
            .sections
            .iter()
            .find_map(|(other, section)| (other == name).then_some(section))
    }

    /// Pair parameter names from the declaration or the prose with their types.
    fn name_params(
        &mut self,
        place: &str,
        params: &[(Option<String>, Ty)],
        given: Option<&[String]>,
    ) -> Vec<(String, Ty)> {
        let unnamed = params.iter().any(|(name, _)| name.is_none());
        match given {
            Some(_) if !unnamed => self.problems.push(format!(
                "{place}: the declaration already names its parameters"
            )),
            Some(names) if names.len() != params.len() => self
                .problems
                .push(format!("{place}: name {} parameters", params.len())),
            None if unnamed && !self.prose.internal => self.missing.push(format!(
                "{place}: parameter names, as in `{}({})`",
                place.rsplit('.').next().unwrap_or(place),
                vec!["name"; params.len()].join(", ")
            )),
            _ => {}
        }
        for (index, (name, ty)) in params.iter().enumerate() {
            if *ty == Ty::Text(UNTYPED.to_owned()) && !self.prose.internal {
                let name = name.clone().unwrap_or_else(|| (index + 1).to_string());
                self.missing.push(format!(
                    "{place}: the declaration gives parameter {name} no type"
                ));
            }
        }
        params
            .iter()
            .enumerate()
            .map(|(index, (name, ty))| {
                let name = given
                    .and_then(|names| names.get(index))
                    .or(name.as_ref())
                    .cloned()
                    .unwrap_or_else(|| format!("arg{}", index + 1));
                (name, ty.clone())
            })
            .collect()
    }

    fn parse_stated(&self, text: &str) -> Ty {
        let source = format!("type Stated = {text}");
        let ast = full_moon::parse_fallible(&source, full_moon::LuaVersion::luau())
            .into_result()
            .unwrap_or_else(|errors| panic!("{}: {text}: {errors:?}", self.module.spec));
        let types = self
            .module
            .types
            .iter()
            .map(|def| def.name.clone())
            .collect();
        let scope = Scope {
            spec: &self.module.spec,
            requires: &self.module.requires,
            types: &types,
        };
        let Some(Stmt::TypeDeclaration(declaration)) = ast.nodes().stmts().next() else {
            panic!("{}: not a type: {text}", self.module.spec);
        };
        scope.ty(declaration.type_definition())
    }

    /// The type of an export after applying what the prose file states.
    fn export_type(&mut self, export: &Export) -> Option<Ty> {
        let place = self.place(export);
        let stated = self
            .section(&export.name)
            .and_then(|section| section.stated.clone());
        let needed = match (&export.ty, export.result_missing) {
            (Some(_), false) => None,
            (Some(_), true) => Some("returns"),
            (None, _) => Some("type"),
        };
        let Some(kind) = needed else {
            if stated.is_some() {
                self.problems.push(format!(
                    "{place}: remove the stated type, the declaration has one"
                ));
            }
            return export.ty.clone();
        };
        let Some((_, text)) = stated.filter(|(given, _)| given == kind) else {
            if !self.prose.internal {
                self.missing.push(format!(
                    "{place}: `<!-- {kind}: T -->`, because the declaration leaves it out"
                ));
            }
            return None;
        };
        let (stated, params) = match &export.ty {
            Some(Ty::Function {
                generics, params, ..
            }) => (
                Ty::Function {
                    generics: generics.clone(),
                    params: params.clone(),
                    result: Box::new(self.parse_stated(&text)),
                },
                Some(params.len()),
            ),
            _ => (self.parse_stated(&text), None),
        };
        match stated_checks(
            &place,
            &self.module.spec,
            &self.module.requires,
            &export.name,
            params,
            &text,
        ) {
            Ok(checks) => self.stated.extend(checks),
            Err(problem) => self.problems.push(problem),
        }
        Some(stated)
    }

    fn place(&self, export: &Export) -> String {
        if export.name.is_empty() {
            self.alias.clone()
        } else {
            format!("{}.{}", self.alias, export.name)
        }
    }

    /// The parts of `ctx` that a context type needs, such as `ctx.fs.read`.
    fn capabilities(&self, ty: &Ty, out: &mut Vec<String>) {
        match self.declarations.expand(ty) {
            Ty::Ref(id) => self.capabilities(&self.declarations.definition(&id).ty, out),
            Ty::Intersection(parts) => {
                for part in &parts {
                    self.capabilities(part, out);
                }
            }
            Ty::Table(entries) => {
                for entry in &entries {
                    let Key::Name(service) = &entry.key else {
                        continue;
                    };
                    let mut inner = match &entry.ty {
                        Ty::Optional(inner) => inner.as_ref().clone(),
                        ty => ty.clone(),
                    };
                    if let Ty::Ref(id) = &inner {
                        inner = self.declarations.definition(id).ty.clone();
                    }
                    let Ty::Table(entries) = inner else {
                        out.push(format!("ctx.{service}"));
                        continue;
                    };
                    for entry in &entries {
                        if let Key::Name(name) = &entry.key {
                            let path = format!("ctx.{service}.{name}");
                            if !out.contains(&path) {
                                out.push(path);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// List what each context type needs and say where a script gets it.
    fn context_section(&mut self, contexts: &[TypeId]) -> String {
        let mut host = Vec::new();
        let id = TypeId {
            module: "@fino/host".to_owned(),
            name: "Context".to_owned(),
        };
        self.capabilities(&Ty::Ref(id), &mut host);
        let mut lists = [String::new(), String::new()];
        let mut services = BTreeSet::new();
        for id in contexts {
            let label = self.label(id);
            let mut parts = Vec::new();
            self.capabilities(&Ty::Ref(id.clone()), &mut parts);
            let outside: Vec<_> = parts.iter().filter(|part| !host.contains(part)).collect();
            for part in &outside {
                services.extend(part.split('.').nth(1).map(str::to_owned));
            }
            // The checker confirms which of the two lists is right.
            if self.declarations.definition(id).exported {
                let place = format!("{}.{label}", self.alias);
                self.stated.push(Stated {
                    source: format!(
                        "--!strict\nlocal host = require(\"@fino/host\")\nlocal documented = require(\"{}\")\nreturn function(ctx: host.Context): documented.{}\n    return ctx\nend\n",
                        id.module, id.name
                    ),
                    name: place,
                    accepted: outside.is_empty(),
                });
            }
            let list: Vec<_> = parts.iter().map(|part| format!("`{part}`")).collect();
            lists[usize::from(!outside.is_empty())]
                .push_str(&format!("- `{label}`: {}\n", list.join(", ")));
        }
        let [satisfied, other] = lists;
        let mut out = String::from("## Context types\n\n");
        if !satisfied.is_empty() {
            out.push_str(&format!("`ctx` is the first value from `host.arguments(...)`. It satisfies {} of these types. A program that embeds Fino can pass a table with only the listed parts.\n\n{satisfied}\n", if other.is_empty() { "all" } else { "the first group" }));
        }
        for service in &services {
            let source = match service.as_str() {
                "agent" => {
                    "The `fino` command does not supply it, only a program that embeds Fino can."
                }
                "mcp" => "`fino --mcp` adds it when the script runs.",
                _ => {
                    self.problems.push(format!(
                        "{}: host.Context has no {service}, say in context_section where it comes from",
                        self.module.spec
                    ));
                    ""
                }
            };
            out.push_str(&format!("`host.Context`, the type of `ctx` from `host.arguments(...)`, has no `{service}` field. {source}\n\n"));
        }
        if !other.is_empty() {
            out.push_str(&format!("These types need it. A strict script names one with a cast, such as `ctx :: {}.Context`.\n\n{other}\n",
                self.alias));
        }
        out
    }

    fn definition_block(&self, id: &TypeId) -> String {
        let def = self.declarations.definition(id);
        let head = format!("type {}{} =", def.name, def.generics);
        let ty = self
            .definition(id)
            .block(&|id| self.label(id), 0, head.len() + 1);
        let space = if ty.starts_with('\n') { "" } else { " " };
        format!("```luau\n{head}{space}{ty}\n```\n\n")
    }

    /// The members written out in a type and the types it includes. `None`
    /// when the type is not a table with named members.
    fn members(ty: &Ty) -> Option<(Vec<&TypeEntry>, Vec<&TypeId>)> {
        let parts = match ty {
            Ty::Intersection(parts) => parts.as_slice(),
            ty => std::slice::from_ref(ty),
        };
        let mut members = Vec::new();
        let mut included = Vec::new();
        for part in parts {
            match part {
                Ty::Ref(id) => included.push(id),
                Ty::Table(entries)
                    if entries
                        .iter()
                        .all(|entry| matches!(entry.key, Key::Name(_))) =>
                {
                    members.extend(entries);
                }
                _ => return None,
            }
        }
        (!members.is_empty()).then_some((members, included))
    }

    fn type_section(&mut self, id: &TypeId) -> String {
        let label = self.label(id);
        let key = format!("type {label}");
        let section = self.section(&key).cloned();
        let place = format!("{}.{label}", self.alias);
        let ty = self.definition(id);
        let members = Self::members(&ty);
        let mut record = json!({
            "name": self.lookup_name(id),
            "kind": "type",
            "summary": section
                .as_ref()
                .and_then(|section| first_prose(&section.body))
                .map(|text| plain(&first_sentence(text))),
        });
        let mut out = format!("### {key}\n\n");
        if members.is_none() {
            record["type"] = json!(self.type_record(&ty).0);
            out.push_str(&self.definition_block(id));
        }
        match &section {
            Some(section) if first_prose(&section.body).is_some() => {
                out.push_str(&render(&section.body));
            }
            _ => {
                self.missing.push(place.clone());
                out.push_str("Not described yet.\n\n");
            }
        }
        out.push_str(&format!("{}\n\n", self.import_line(id)));
        let mut described: Vec<_> = section
            .iter()
            .flat_map(|section| section.members.iter().cloned())
            .collect();
        if let Some((members, included)) = members {
            let mut records = Vec::new();
            if !included.is_empty() {
                let names: Vec<_> = included.iter().map(|id| self.lookup_name(id)).collect();
                record["includes"] = json!(names);
            }
            for included in included {
                out.push_str(&format!(
                    "It also has every member of `{}`.\n\n",
                    self.label(included)
                ));
            }
            for entry in members {
                let Key::Name(name) = &entry.key else {
                    unreachable!("only named members");
                };
                let place = format!("{place}.{name}");
                let member = described
                    .iter()
                    .position(|member| member.name == *name)
                    .map(|index| described.remove(index));
                let written = member
                    .as_ref()
                    .is_some_and(|member| !member.text.is_empty());
                let given = member.as_ref().and_then(|member| member.params.as_deref());
                let read = if entry.read { "read " } else { "" };
                let summary = member
                    .as_ref()
                    .filter(|_| written)
                    .map(|member| plain(&member.text));
                let mut record = json!({"name": name, "summary": summary});
                let head = if let Ty::Function {
                    generics,
                    params,
                    result,
                } = &entry.ty
                {
                    let method = matches!(params.first(), Some((_, Ty::Ref(first))) if first == id);
                    let params = self.name_params(&place, &params[usize::from(method)..], given);
                    let path = format!("{label}{}{name}", if method { ':' } else { '.' });
                    let signature = self.signature(&path, generics, &params, result);
                    record["signature"] = json!(signature);
                    record["params"] = json!(self.params_record(&params));
                    record["returns"] = json!(result.result_text(&|id| self.label(id)));
                    read.to_owned() + &signature
                } else {
                    if given.is_some() {
                        self.problems
                            .push(format!("{place}: only functions have parameters"));
                    }
                    let (ty, optional) = self.type_record(&entry.ty);
                    record["type"] = json!(ty);
                    record["optional"] = json!(optional);
                    entry.prefix(&|id| self.label(id)) + &ty
                };
                if entry.read {
                    record["read_only"] = json!(true);
                }
                records.push(record);
                match member {
                    Some(member) if written => {
                        out.push_str(&format!("- `{head}`: {}\n", member.text));
                    }
                    _ => {
                        self.missing.push(place);
                        out.push_str(&format!("- `{head}`\n"));
                    }
                }
            }
            out.push('\n');
            record["members"] = json!(records);
        }
        let mut types = self.lookup_names(std::iter::once(&ty));
        types.retain(|name| record["name"] != **name);
        record["types"] = json!(types);
        self.records.push(record);
        for member in described {
            self.problems
                .push(format!("{place}.{} does not exist", member.name));
        }
        if let Some(section) = &section {
            if section.params.is_some() || section.stated.is_some() {
                self.problems.push(format!(
                    "{place}: a type takes no parameters or stated type"
                ));
            }
            out.push_str(&render(&section.rest));
        }
        out
    }

    /// How a script can write the name of a type.
    fn import_line(&self, id: &TypeId) -> String {
        let reexported = self
            .module
            .types
            .iter()
            .find(|def| def.exported && self.id(def) == *id);
        if let Some(def) = reexported {
            format!(
                "Type name in a script: `{}.{}{}`.",
                self.alias, def.name, def.generics
            )
        } else if self.declarations.definition(id).exported {
            format!(
                "Type name in a script: `types.{}`, after `local types = require(\"{}\")`.",
                id.name, id.module
            )
        } else {
            "No module exports this type name.".to_owned()
        }
    }

    fn page(&mut self) -> String {
        let spec = self.module.spec.clone();
        let internal = self.prose.internal;
        let mut out = format!(
            "<!-- Generated from crates/fino/reference/{0}.md and the declarations in crates/fino/stdlib. Do not edit. Run: {REGENERATE} -->\n\n# {1}\n\n",
            slug(&spec),
            title(&spec),
        );
        let mut order: Vec<TypeId> = Vec::new();
        match self.prose.intro.split_first() {
            Some((Part::Prose(summary), more)) => out.push_str(&format!(
                "{summary}\n\n```luau\nlocal {} = require(\"{spec}\")\n```\n\n{}",
                self.alias,
                render(more)
            )),
            _ => self
                .problems
                .push(format!("{spec}: start the prose with a summary paragraph")),
        }

        let mut exports = Vec::new();
        for export in &self.module.exports {
            let ty = self.export_type(export);
            exports.push((export, ty.map(|ty| self.declarations.expand(&ty))));
        }

        // Types reachable from the exports first, then the other exported ones.
        for ty in exports.iter().filter_map(|(_, ty)| ty.as_ref()) {
            self.collect(ty, &mut order);
        }
        let used = order.len();
        let mut aliases = Vec::new();
        for def in self.module.types.iter().filter(|def| def.exported) {
            let id = self.id(def);
            if self.declarations.is_inlined(&id) && !internal {
                aliases.push((&def.name, self.definition(&id)));
            } else if !order.contains(&id) {
                order.push(id.clone());
                self.collect(&self.definition(&id), &mut order);
            }
        }
        let mut contexts = Vec::new();
        let mut providers = Vec::new();
        let mut types = Vec::new();
        let mut foreign = Vec::new();
        for (index, id) in order.into_iter().enumerate() {
            if internal {
                // An internal page lists only what the module itself declares.
                if id.module == spec {
                    types.push(id);
                }
            } else if is_context(&id) {
                contexts.push(id);
            } else if !self.is_family(&id) {
                foreign.push(id);
            } else if index >= used && self.context_uses(&id) {
                providers.push(id);
            } else {
                types.push(id);
            }
        }

        if !internal {
            for (export, _) in &exports {
                let summary = self
                    .section(&export.name)
                    .and_then(|section| first_prose(&section.body))
                    .map(|text| format!(": {}", first_sentence(text)))
                    .unwrap_or_default();
                let place = self.place(export);
                out.push_str(&format!("- [`{place}`](#{}){summary}\n", anchor(&place)));
            }
            let links: Vec<_> = types
                .iter()
                .map(|id| {
                    let label = self.label(id);
                    format!("[`{label}`](#{})", anchor(&format!("type {label}")))
                })
                .collect();
            if !links.is_empty() {
                out.push_str(&format!("- Types: {}\n", links.join(", ")));
            }
            out.push('\n');
        }

        let mut known: BTreeSet<String> = BTreeSet::new();
        for (export, ty) in &exports {
            known.insert(export.name.clone());
            let section = self.section(&export.name).cloned();
            out.push_str(&self.export_section(export, ty.as_ref(), section.as_ref()));
        }

        if !types.is_empty() {
            out.push_str("## Types\n\n");
        }
        for id in &types {
            if internal {
                let block = self.definition_block(id);
                out.push_str(&format!("### type {}\n\n{block}", id.name));
            } else {
                known.insert(format!("type {}", self.label(id)));
                let section = self.type_section(id);
                out.push_str(&section);
            }
        }
        let owner = self.declarations.owner(&spec);
        if internal && owner != spec && !types.is_empty() {
            out.push_str(&format!(
                "The [{}]({}.md) page describes the types that its functions use.\n\n",
                title(owner),
                slug(owner)
            ));
        }
        if !aliases.is_empty() {
            out.push_str("## Short type names\n\nThe signatures on this page write these types out in full.\n\n");
            for (name, ty) in &aliases {
                let ty = ty.text(&|id| self.label(id));
                out.push_str(&format!("- `{}.{name}` = `{ty}`\n", self.alias));
            }
            out.push('\n');
        }
        if !foreign.is_empty() {
            out.push_str("## Types from other modules\n\n");
            for id in &foreign {
                let owner = self.declarations.owner(&id.module);
                out.push_str(&format!(
                    "`{}` is described on the [{}]({}.md) page.\n\n{}",
                    self.label(id),
                    title(owner),
                    slug(owner),
                    self.definition_block(id)
                ));
            }
        }
        if !contexts.is_empty() {
            let context = self.context_section(&contexts);
            out.push_str(&context);
        }
        if !providers.is_empty() {
            out.push_str("A program that embeds Fino supplies values of these types through its own `ctx`. Scripts do not use them.\n\n");
            for id in &providers {
                out.push_str(&self.definition_block(id));
            }
        }

        for (name, _) in &self.prose.sections {
            if !known.contains(name) {
                self.problems.push(format!("{spec}: {name} does not exist"));
            }
        }
        out.truncate(out.trim_end().len());
        out.push('\n');
        out
    }

    fn export_section(
        &mut self,
        export: &Export,
        ty: Option<&Ty>,
        section: Option<&Section>,
    ) -> String {
        let place = self.place(export);
        let mut record = json!({
            "name": format!("{}.{}", title(&self.module.spec), export.name),
            "kind": "value",
            "signature": null,
            "summary": section
                .and_then(|section| first_prose(&section.body))
                .map(|text| plain(&first_sentence(text))),
        });
        let head = match ty {
            Some(Ty::Function {
                generics,
                params,
                result,
            }) => {
                let given = section.and_then(|section| section.params.as_deref());
                let params = self.name_params(&place, params, given);
                let line = self.signature(&place, generics, &params, result);
                record["kind"] = json!("function");
                record["signature"] = json!(line);
                record["params"] = json!(self.params_record(&params));
                record["returns"] = json!(result.result_text(&|id| self.label(id)));
                if line.len() <= WIDTH {
                    line
                } else {
                    let params: Vec<_> = params
                        .iter()
                        .map(|(name, ty)| {
                            format!("    {name}: {}\n", ty.text(&|id| self.label(id)))
                        })
                        .collect();
                    let result = result.result_text(&|id| self.label(id));
                    format!(
                        "{place}{generics}(\n{}): {result}",
                        params.join("").replace('\n', ",\n")
                    )
                }
            }
            Some(ty) => {
                let (ty, _) = self.type_record(ty);
                let line = format!("{place}: {ty}");
                record["signature"] = json!(line);
                record["type"] = json!(ty);
                line
            }
            None => format!("{place} -- the declaration states no type"),
        };
        record["types"] = json!(self.lookup_names(ty.into_iter()));
        if !self.prose.internal {
            self.records.push(record);
        }
        let mut out = format!("## {place}\n\n```luau\n{head}\n```\n\n");
        match section {
            Some(section) if first_prose(&section.body).is_some() => {
                out.push_str(&render(&section.body));
                let example = section
                    .body
                    .iter()
                    .any(|part| matches!(part, Part::Fence(fence) if fence.language == "luau"));
                if !example && !self.prose.internal {
                    self.missing.push(format!("{place}: an example"));
                }
            }
            _ if self.prose.internal => {}
            _ => {
                self.missing.push(place);
                out.push_str("Not described yet.\n\n");
            }
        }
        out
    }

    /// Add the types named by `ty`, and by those types, in reading order.
    fn collect(&self, ty: &Ty, order: &mut Vec<TypeId>) {
        let mut next = Vec::new();
        walk(ty, &mut |id| {
            if !order.contains(id) {
                order.push(id.clone());
                next.push(id.clone());
            }
        });
        for id in next {
            // Another module's page describes what its types refer to, and a
            // context refers to provider types that scripts do not see.
            if !is_context(&id) && self.is_family(&id) {
                self.collect(&self.definition(&id), order);
            }
        }
    }

    fn context_uses(&self, target: &TypeId) -> bool {
        self.module.types.iter().any(|def| {
            def.name.ends_with("Context")
                && self
                    .declarations
                    .mentions(&def.ty, target, &mut BTreeSet::new())
        })
    }
}

/// What a module with this source and prose still needs.
#[allow(dead_code, reason = "only the test calls this")]
pub fn missing_in(source: &str, prose: &str) -> Vec<String> {
    let declarations = Declarations {
        modules: BTreeMap::new(),
    };
    let module = parse_module(&declarations, "@fino/sample", source).expect("no re-exports");
    let declarations = Declarations {
        modules: BTreeMap::from([("@fino/sample".to_owned(), module)]),
    };
    let mut builder = Builder {
        declarations: &declarations,
        module: &declarations.modules["@fino/sample"],
        prose: &parse_prose("sample", prose),
        alias: "sample".to_owned(),
        missing: Vec::new(),
        problems: Vec::new(),
        stated: Vec::new(),
        records: Vec::new(),
    };
    builder.page();
    builder.missing
}

pub fn build() -> Reference {
    let declarations = Declarations::load();
    let mut reference = Reference::default();
    let mut index = [String::new(), String::new()];
    let mut specs: Vec<_> = declarations.modules.keys().cloned().collect();
    // Only `@fino/task` can require these two, so they have no page.
    specs.retain(|spec| spec != "@fino/task-core" && spec != "@fino/task-channel");
    // Fino's own modules first, in name order.
    specs.sort_by_key(|spec| (!spec.starts_with("@fino/"), spec.clone()));
    for spec in &specs {
        let file = format!("{}.md", slug(spec));
        let path = crate_dir().join("reference").join(&file);
        if !path.exists() {
            reference
                .problems
                .push(format!("{spec}: crates/fino/reference/{file} is missing"));
            continue;
        }
        let prose = parse_prose(&format!("reference/{file}"), &read_text(&path));
        let alias = spec.rsplit('/').next().expect("a module name");
        let mut builder = Builder {
            declarations: &declarations,
            module: &declarations.modules[spec],
            prose: &prose,
            alias: alias.replace('-', "_"),
            missing: Vec::new(),
            problems: Vec::new(),
            stated: Vec::new(),
            records: Vec::new(),
        };
        let page = builder.page();
        let names: Vec<_> = builder
            .module
            .exports
            .iter()
            .filter(|export| !export.name.is_empty())
            .map(|export| format!("`{}`", export.name))
            .collect();
        let mut problems = builder.problems;
        problems.extend(prose.problems.iter().cloned());
        if !builder.missing.is_empty() {
            reference.missing.insert(spec.clone(), builder.missing);
        }
        reference.stated.extend(builder.stated);
        reference.records.extend(builder.records);
        reference
            .examples
            .extend(examples(spec, "", &prose.intro, &mut problems));
        for (name, section) in &prose.sections {
            let parts: Vec<_> = section.body.iter().chain(&section.rest).cloned().collect();
            reference
                .examples
                .extend(examples(spec, name, &parts, &mut problems));
        }
        reference.problems.extend(problems);
        let summary = first_prose(&prose.intro).map_or_else(String::new, first_sentence);
        let mut line = format!("- [{}]({file}): {summary}", title(spec));
        if !prose.internal && !names.is_empty() {
            line.push_str(&format!(" Exports {}.", names.join(", ")));
        }
        index[usize::from(prose.internal)].push_str(&(line + "\n"));
        reference.pages.insert(file, page);
    }
    for entry in fs::read_dir(crate_dir().join("reference")).expect("the prose directory") {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if !specs
            .iter()
            .any(|spec| name == format!("{}.md", slug(spec)))
        {
            reference.problems.push(format!(
                "crates/fino/reference/{name} matches no module in src/stdlib.rs"
            ));
        }
    }
    let (intro, _) = INDEX.split_once("\n## Modules").expect("the module list");
    let intro = intro.trim_start().trim_start_matches("# Module reference");
    let (examples, problems) = examples_in("README", intro);
    reference.examples.extend(examples);
    reference.problems.extend(problems);
    reference.problems.sort();
    reference.pages.insert(
        "README.md".to_owned(),
        format!(
            "<!-- Generated from crates/fino/reference and the declarations in crates/fino/stdlib. Do not edit. Run: {REGENERATE} -->\n\n{}\n{}\n## Internal and type-only modules\n\nThese support the modules above. Scripts rarely need them.\n\n{}\n{}",
            INDEX.trim_start(),
            index[0],
            index[1],
            json_section(&reference.records),
        ),
    );
    let lines: Vec<_> = reference
        .records
        .iter()
        .map(|record| format!("{record}\n"))
        .collect();
    reference.pages.insert(RECORDS.to_owned(), lines.concat());
    reference.modules = specs;
    reference
}

/// How to read the JSON form, with one record as the example.
fn json_section(records: &[Value]) -> String {
    let sample = records
        .iter()
        .find(|record| record["name"] == "process.run")
        .expect("process.run is documented");
    let sample = serde_json::to_string_pretty(sample).expect("a JSON record");
    format!("{}```json\n{sample}\n```\n{JSON_FIELDS}", JSON.trim_start())
}

const JSON: &str = r#"
## JSON

`fino doc --json` prints signatures and summaries for programs, as one JSON object on each line. The pages have the full text and the examples.

- `fino doc --json` prints the `name` and `summary` of every function and value.
- `fino doc --json process` prints those of one module.
- `fino doc --json process.run` prints one entry. It also takes a type, `process.RunOptions`, and a member, `process.RunOptions.timeout`.

The line for `process.run`, spread out here:

"#;

const JSON_FIELDS: &str = r#"
- `kind` is `function`, `value` or `type`. A value has a `signature` and a `type`. A type without named members has a `type`.
- `summary` is the first sentence of the description, or the whole text for a member. It is `null` when nothing is written yet.
- Types are Luau types, written as on the pages. `optional` is true when the type is written with `?` or `nil`.
- `returns` is `()` for a function that returns nothing.
- `types` lists the names to look up next, so use it instead of the names in a signature. It leaves out the context types, because a script passes the `ctx` from `host.arguments(...)`.
- A type with named members has `members`, and `includes` names the types whose members it also has. A member has a `name` and `summary`, then either `signature`, `params` and `returns` or `type` and `optional`. `read_only` is true when a script can read it but not assign to it.
- A member that comes from an included type is printed under the name of that type: `fino doc --json sqlite.Connection.query` prints `sqlite.Statements.query`.

A name that does not exist prints the closest names on standard error and exits with status 1. The internal modules are not included.
"#;

const INDEX: &str = r#"
# Module reference

One page for each module that ships inside the `fino` binary. `fino doc` prints this list, `fino doc fs` prints a page and `fino doc fs.read` prints one entry. Programs can read the same data [as JSON](#json).

How to read a signature:

- `fs.read(ctx: Context, path: string): string` takes a context and a path and returns a string.
- `T?` means the value can be `nil`. Leave out a trailing parameter of such a type when you do not need it.
- `{T}` is an array of `T`, and `{[string]: T}` is a table with string keys.
- `()` as a result means the function returns nothing.
- `read` before a field or function means scripts can use it but not assign to it.
- `Child.wait()` is called with a dot on the value you hold, such as `child.wait()`. `Connection:query(...)` is called with a colon, such as `db:query(...)`. `fino doc` accepts both forms: `fino doc sqlite.Connection:query`.

Functions that reach outside the script take `ctx` first. A script gets it from [`host`](host.md), and that page explains the `-- fino: script` line:

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx, argv = host.arguments(...)

print(#fs.list(ctx, argv[1] or "."))
```

In a directory that holds only this script it prints:

```text
1
```

A function reports a failure by raising an error. `pcall` catches it. The error is not always a string: `tostring(err)` gives its message, and `print` shows it.

Save an example as `example.luau`, check it with `fino check example.luau` and run it with `fino example.luau`.

## Modules

Start with [host](host.md), [fs](fs.md) and [process](process.md).
"#;
