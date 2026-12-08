//! Source-spanned Fino forms and their lowering to strict Luau.
mod macros;
mod reload;
pub(crate) use reload::{LoadedBindings, ReloadTarget, compile_reload};
pub(crate) mod prompt;

use crate::frontend::{Definition, Generated, Reader};
use crate::modules::SourceFiles;
use std::{collections::HashSet, ops::Range, path::Path};

#[derive(Clone)]
struct Form {
    raw: String,
    origin: Range<usize>,
    children: Vec<Form>,
    fresh_id: Option<usize>,
    // Synthesized syntax borrows a source span for diagnostics but does not
    // have an authored definition at that span.
    authored: bool,
}

enum ReadError {
    Incomplete(String),
    Invalid(String),
}

impl From<String> for ReadError {
    fn from(message: String) -> Self {
        Self::Invalid(message)
    }
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Incomplete(message) | Self::Invalid(message) => f.write_str(message),
        }
    }
}

impl Form {
    fn read(reader: &mut Reader<'_>, depth: usize) -> std::result::Result<Self, ReadError> {
        let token = reader.token()?;
        if depth > 128 {
            return Err(reader
                .error(token.start, "script forms are nested too deeply")
                .into());
        }
        let close = match token.raw {
            "(" => Some(")"),
            "[" => Some("]"),
            "{" => Some("}"),
            ")" | "]" | "}" => {
                return Err(reader
                    .error(token.start, "unexpected closing delimiter")
                    .into());
            }
            _ => None,
        };
        let mut children = Vec::new();
        if let Some(close) = close {
            loop {
                reader.skip_trivia();
                if reader.pos == reader.source.len() {
                    return Err(ReadError::Incomplete(reader.error(
                        token.start,
                        &format!("unclosed '{}', expected '{close}'", token.raw),
                    )));
                }
                if reader.source[reader.pos..].starts_with(close) {
                    reader.pos += 1;
                    break;
                }
                children.push(Self::read(reader, depth + 1)?);
            }
        }
        Ok(Self {
            raw: token.raw.to_owned(),
            origin: token.start..reader.pos,
            children,
            fresh_id: None,
            authored: true,
        })
    }

    fn raw(&self) -> &str {
        &self.raw
    }
    fn is_call(&self, name: &str) -> bool {
        self.raw == "(" && self.children.first().is_some_and(|head| head.raw == name)
    }
}

type Result<T> = std::result::Result<T, String>;

pub(crate) fn compile_with_sources(
    path: &Path,
    source: &str,
    files: &SourceFiles,
) -> Result<(Generated, Option<LoadedBindings>)> {
    let forms = expanded_forms(path, source, files)?;
    emit(
        Reader { source, pos: 0 },
        &forms,
        path.extension().is_some_and(|e| e == "fino"),
    )
    .map_err(|error| format!("{}:{error}", path.display()))
}

fn expanded_forms(path: &Path, source: &str, files: &SourceFiles) -> Result<Vec<Form>> {
    let mut forms = read_forms(path, source)?;
    if forms.iter().any(|f| f.is_call("require-macros")) {
        forms = macros::expand(path, source, forms, files)?;
    }
    Ok(forms)
}

fn read_forms(path: &Path, source: &str) -> Result<Vec<Form>> {
    let mut reader = Reader { source, pos: 0 };
    let mut forms = Vec::new();
    loop {
        reader.skip_trivia();
        if reader.pos == source.len() {
            break;
        }
        forms.push(
            Form::read(&mut reader, 0).map_err(|error| format!("{}:{error}", path.display()))?,
        );
    }
    Ok(forms)
}

/// Discover authored imports without loading or executing a macro module.
pub(crate) fn staging_imports(path: &Path, source: &str) -> Result<Vec<String>> {
    let forms = read_forms(path, source)?;
    if !forms.iter().any(|f| f.is_call("require-macros")) {
        let (generated, _) = emit(
            Reader { source, pos: 0 },
            &forms,
            path.extension().is_some_and(|ext| ext == "fino"),
        )?;
        return crate::modules::imports::relative_imports(&generated.text);
    }
    // Expansion belongs to the guest. In macro sources collect written
    // literal calls conservatively, including imports of transformers.
    fn collect(form: &Form, paths: &mut Vec<String>) {
        if (form.is_call("require") || form.is_call("require-macros"))
            && let Some(arg) = form.children.get(1)
            && let Ok(spec) = serde_json::from_str::<String>(arg.raw())
            && (spec.starts_with("./") || spec.starts_with("../"))
        {
            paths.push(spec);
        }
        for child in &form.children {
            collect(child, paths);
        }
    }
    let mut paths = Vec::new();
    for form in &forms {
        collect(form, &mut paths);
    }
    Ok(paths)
}

fn emit<'a>(
    reader: Reader<'a>,
    forms: &'a [Form],
    script: bool,
) -> Result<(Generated, Option<LoadedBindings>)> {
    let Some((last, earlier)) = forms.split_last() else {
        return Err(reader.error(0, "expected a script expression"));
    };
    let mut emitter = Emitter::new(reader);
    if script {
        emitter.write("local _ctx, _argv: {string} = ...\n");
        for (name, local) in [("ctx", "_ctx"), ("argv", "_argv")] {
            emitter.used.insert(local.to_owned());
            emitter.locals.push((name.to_owned(), local.to_owned()));
        }
    }
    emitter.register_exported_types(earlier)?;
    emitter.loading = reload::LoadingBindings::for_tail(last);
    for form in earlier {
        if form.is_call("defn") {
            emitter.with_origin(form, |emitter| emitter.definition(form))?;
        } else if form.is_call("export-type") {
            emitter.with_origin(form, |emitter| emitter.export_type(form))?;
        } else {
            emitter.statement(form, false)?;
        }
    }
    emitter.statement(last, true)?;
    Ok((emitter.out, emitter.loading.map(|state| state.finish())))
}

struct Emitter<'a> {
    reader: Reader<'a>,
    out: Generated,
    locals: Vec<(String, String)>,
    type_aliases: HashSet<String>,
    used: HashSet<String>,
    indent: usize,
    origin: Option<Range<usize>>,
    references: Option<reload::References>,
    loading: Option<reload::LoadingBindings<'a>>,
    prompt_types: prompt::TypeNamespaces,
    source_lines: Vec<usize>,
}

pub(crate) fn name(s: &str) -> bool {
    let mut bytes = s.bytes();
    bytes
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        && bytes.all(|c| c.is_ascii_alphanumeric() || b"_-?!".contains(&c))
}

pub(crate) fn valid_binding(s: &str) -> bool {
    name(s) && !matches!(s, "nil" | "true" | "false")
}

fn reserved(s: &str) -> bool {
    matches!(
        s,
        "and"
            | "break"
            | "do"
            | "else"
            | "elseif"
            | "end"
            | "false"
            | "for"
            | "function"
            | "if"
            | "in"
            | "local"
            | "nil"
            | "not"
            | "or"
            | "repeat"
            | "return"
            | "then"
            | "true"
            | "until"
            | "while"
            | "continue"
            | "type"
            | "export"
            | "const"
    )
}

pub(crate) fn builtin(s: &str) -> bool {
    matches!(
        s,
        "assert"
            | "bit32"
            | "buffer"
            | "coroutine"
            | "error"
            | "getmetatable"
            | "ipairs"
            | "math"
            | "next"
            | "pairs"
            | "pcall"
            | "print"
            | "rawequal"
            | "rawget"
            | "rawlen"
            | "rawset"
            | "require"
            | "select"
            | "setmetatable"
            | "string"
            | "table"
            | "tonumber"
            | "tostring"
            | "type"
            | "typeof"
            | "unpack"
            | "utf8"
            | "vector"
            | "xpcall"
    )
}

fn is_field(name: &str) -> bool {
    !reserved(name) && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

const PRIMITIVE_TYPES: &[&str] = &["number", "string", "boolean", "any", "nil", "unknown"];

impl<'a> Emitter<'a> {
    fn new(reader: Reader<'a>) -> Self {
        let mut emitter = Self {
            source_lines: std::iter::once(0)
                .chain(
                    reader
                        .source
                        .match_indices('\n')
                        .map(|(offset, _)| offset + 1),
                )
                .collect(),
            reader,
            out: Generated::default(),
            locals: Vec::new(),
            type_aliases: HashSet::new(),
            // Generated discard statements and sequence loops bind this name.
            used: HashSet::from(["_".to_owned()]),
            indent: 0,
            origin: None,
            references: None,
            loading: None,
            prompt_types: prompt::TypeNamespaces::default(),
        };
        emitter.write("--!strict\n");
        emitter
    }
    fn err(&self, f: &Form, msg: &str) -> String {
        self.reader.error(f.origin.start, msg)
    }
    // Generated constructs (including implicit nil returns and closure wrappers)
    // point back to the nearest form. Exact token mappings take precedence.
    fn with_origin<T>(
        &mut self,
        form: &Form,
        emit: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let outer = self.origin.replace(form.origin.clone());
        let result = emit(self);
        self.origin = outer;
        result
    }
    fn write(&mut self, s: &str) {
        self.out.push(s, self.origin.as_ref());
    }
    fn mark(&mut self, form: &Form, s: &str) {
        self.out.push(s, Some(&form.origin));
    }
    fn margin(&mut self) {
        for _ in 0..self.indent {
            self.write("    ");
        }
    }
    fn fresh(&mut self, stem: String) -> String {
        if self.used.insert(stem.clone()) {
            return stem;
        }
        let mut i = 2;
        loop {
            let s = format!("{stem}_{i}");
            if self.used.insert(s.clone()) {
                return s;
            }
            i += 1;
        }
    }
    fn binding(&mut self, form: &Form) -> Result<String> {
        let s = form.raw();
        if !valid_binding(s) {
            return Err(self.err(form, "expected a binding name"));
        }
        let mut clean = s.replace('-', "_").replace('?', "_p").replace('!', "_bang");
        if reserved(&clean) || builtin(&clean) {
            clean.insert_str(0, "v_");
        }
        Ok(self.fresh(clean))
    }
    fn declare(&mut self, form: &Form) -> Result<()> {
        let clean = self.binding(form)?;
        self.mark(form, &clean);
        self.locals.push((form.raw().to_owned(), clean));
        Ok(())
    }
    fn resolve(&self, s: &str) -> Option<&str> {
        self.locals
            .iter()
            .rev()
            .find_map(|(name, local)| (name == s).then_some(local.as_str()))
    }
    fn reference(&mut self, name: &str) -> Option<String> {
        let binding = self.resolve(name)?.to_owned();
        if let Some(log) = &mut self.references {
            log.reads.insert(binding.clone());
        }
        Some(binding)
    }
    fn symbol(&mut self, form: &Form) -> Result<()> {
        let s = form.raw();
        let mut parts = s.split('.');
        let first = parts.next().unwrap();
        let mut code = if let Some(local) = self.reference(first) {
            local
        } else if builtin(first) {
            first.into()
        } else {
            return Err(self.err(form, &format!("unbound symbol '{first}'")));
        };
        for field in parts {
            if !name(field) {
                return Err(self.err(form, "invalid member name"));
            }
            if is_field(field) {
                code.push('.');
                code.push_str(field);
            } else {
                code.push_str(&format!("[\"{field}\"]"));
            }
        }
        self.mark(form, &code);
        Ok(())
    }
    fn key<'b>(&self, f: &'b Form) -> Result<&'b str> {
        f.raw()
            .strip_prefix(':')
            .filter(|s| name(s))
            .ok_or_else(|| self.err(f, "expected a field keyword"))
    }
    fn sequence<'b>(&self, f: &'b Form, opener: &str) -> Result<&'b [Form]> {
        if f.raw() == opener {
            Ok(&f.children)
        } else {
            Err(self.err(f, &format!("expected '{opener}'")))
        }
    }
    fn arity(&self, f: &Form, args: &[Form], n: usize) -> Result<()> {
        if args.len() == n {
            Ok(())
        } else {
            Err(self.err(f, &format!("'{}' expects {n} arguments", f.raw())))
        }
    }
    fn annotation<'b>(&self, forms: &mut &'b [Form]) -> Result<Option<&'b Form>> {
        let Some(first) = forms.first() else {
            return Ok(None);
        };
        if !first.raw().starts_with('^') {
            return Ok(None);
        }
        *forms = &forms[1..];
        if first.raw() == "^" {
            let Some((ty, rest)) = forms.split_first() else {
                return Err(self.err(first, "expected a record or array type"));
            };
            if !matches!(ty.raw(), "{" | "[") {
                return Err(self.err(ty, "expected a record or array type"));
            }
            *forms = rest;
            return Ok(Some(ty));
        }
        Ok(Some(first))
    }
    fn ty(&mut self, form: &Form) -> Result<()> {
        if form.raw() == "[" {
            let [element] = form.children.as_slice() else {
                return Err(self.err(form, "array type expects one element type"));
            };
            self.mark(form, "{");
            self.ty(element)?;
            self.write("}");
        } else if form.raw() == "{" {
            self.mark(form, "{ ");
            for (i, pair) in form.children.chunks(2).enumerate() {
                let [k, v] = pair else {
                    return Err(self.err(&pair[0], "record field needs a type"));
                };
                if i > 0 {
                    self.write(", ");
                }
                self.field_decl(k)?;
                self.write(": ");
                self.ty(v)?;
            }
            self.write(" }");
        } else {
            let s = form.raw().trim_start_matches('^');
            if let Some((alias, exported)) = s.split_once('.')
                && let Some(binding) = self.reference(alias)
                && name(exported)
                && is_field(exported)
            {
                let namespace = self.prompt_types.identifier(&binding);
                let qualified = format!("{namespace}.{exported}");
                self.mark(form, &qualified);
                return Ok(());
            }
            if !PRIMITIVE_TYPES.contains(&s) && !self.type_aliases.contains(s) {
                return Err(self.err(form, "unsupported type hint"));
            }
            self.mark(form, s);
        }
        Ok(())
    }
    fn exported_type_parts<'b>(&self, form: &'b Form) -> Result<(&'b Form, &'b Form)> {
        let [_, alias, ty] = form.children.as_slice() else {
            return Err(self.err(form, "expected (export-type NAME TYPE)"));
        };
        Ok((alias, ty))
    }
    fn register_exported_types(&mut self, forms: &[Form]) -> Result<()> {
        for form in forms.iter().filter(|form| form.is_call("export-type")) {
            let (alias, _) = self.exported_type_parts(form)?;
            let alias_name = alias.raw();
            if !name(alias_name)
                || !is_field(alias_name)
                || alias_name == "typeof"
                || PRIMITIVE_TYPES.contains(&alias_name)
            {
                return Err(self.err(alias, "expected a Luau type identifier"));
            }
            if !self.type_aliases.insert(alias_name.to_owned()) {
                return Err(self.err(alias, &format!("duplicate type alias '{alias_name}'")));
            }
        }
        Ok(())
    }
    fn export_type(&mut self, form: &Form) -> Result<()> {
        let (alias, ty) = self.exported_type_parts(form)?;
        self.write("export type ");
        self.mark(alias, alias.raw());
        self.write(" = ");
        self.ty(ty)?;
        self.write("\n");
        Ok(())
    }
    fn field_decl(&mut self, f: &Form) -> Result<()> {
        let key = self.key(f)?;
        let text = if is_field(key) {
            key.to_owned()
        } else {
            format!("[\"{key}\"]")
        };
        self.mark(f, &text);
        Ok(())
    }
    fn params(&mut self, f: &Form, returns: Option<&Form>) -> Result<()> {
        let mut forms = self.sequence(f, "[")?;
        self.write("(");
        let mut seen = HashSet::new();
        let mut bindings = Vec::new();
        while !forms.is_empty() {
            if !seen.is_empty() {
                self.write(", ");
            }
            let hint = self.annotation(&mut forms)?;
            let (p, rest) = forms
                .split_first()
                .ok_or_else(|| self.err(f, "expected parameter after type hint"))?;
            if !seen.insert(p.raw()) {
                return Err(self.err(p, "duplicate parameter"));
            }
            let binding = self.binding(p)?;
            self.mark(p, &binding);
            bindings.push((p.raw().to_owned(), binding));
            if let Some(hint) = hint {
                self.write(": ");
                self.ty(hint)?;
            }
            forms = rest;
        }
        self.write(")");
        if let Some(hint) = returns {
            self.write(": ");
            self.ty(hint)?;
        }
        // Parameter and return annotations share the enclosing type scope.
        self.locals.extend(bindings);
        Ok(())
    }

    fn definition(&mut self, f: &Form) -> Result<()> {
        let mut args = &f.children[1..];
        let hint = self.annotation(&mut args)?;
        let [name, rest @ ..] = args else {
            return Err(self.err(f, "expected defn name, parameters, and body"));
        };
        self.margin();
        self.write("local function ");
        self.declare(name)?;
        self.function(f, rest, hint, true)?;
        self.write("\n\n");
        Ok(())
    }

    fn function(
        &mut self,
        form: &Form,
        parts: &[Form],
        hint: Option<&Form>,
        named: bool,
    ) -> Result<()> {
        let (doc, parts) = match parts {
            [doc, rest @ ..] if named && doc.raw().starts_with('"') => (Some(doc), rest),
            _ => (None, parts),
        };
        let [params, body @ ..] = parts else {
            return Err(self.err(form, "function expects a parameter vector"));
        };
        // A lone string in the body is the function's result.
        let (doc, body) = match body {
            [first, rest @ ..]
                if doc.is_none() && first.raw().starts_with('"') && !rest.is_empty() =>
            {
                (Some(first), rest)
            }
            _ => (doc, body),
        };
        if form.authored && form.children[0].authored && params.authored && params.raw() == "[" {
            let source = self.reader.source;
            let line = self
                .source_lines
                .partition_point(|&offset| offset <= form.origin.start);
            let column = source[self.source_lines[line - 1]..form.origin.start]
                .chars()
                .count()
                + 1;
            self.out.definitions.push(Definition {
                generated_line: self.out.line(),
                line,
                column,
                params: source[params.origin.clone()].to_owned(),
                return_hint: hint.map(|h| {
                    let text = &source[h.origin.clone()];
                    if matches!(h.raw(), "{" | "[") {
                        format!("^{text}")
                    } else {
                        text.to_owned()
                    }
                }),
                doc: doc.and_then(|d| serde_json::from_str(d.raw()).ok()),
                source: source[form.origin.clone()].to_owned(),
            });
        }
        let scope = self.locals.len();
        self.params(params, hint)?;
        self.write("\n");
        self.indent += 1;
        self.body(body, true)?;
        self.indent -= 1;
        self.margin();
        self.write("end");
        self.locals.truncate(scope);
        Ok(())
    }
    fn body(&mut self, forms: &[Form], tail: bool) -> Result<()> {
        let Some((last, rest)) = forms.split_last() else {
            if tail {
                self.margin();
                self.write("return nil\n");
            }
            return Ok(());
        };
        for form in rest {
            self.statement(form, false)?;
        }
        self.statement(last, tail)
    }
    fn scoped_body(&mut self, forms: &[Form], tail: bool) -> Result<()> {
        self.indent += 1;
        self.body(forms, tail)?;
        self.indent -= 1;
        Ok(())
    }
    // In tail position, return branch/body results directly. Only a statement-like
    // form used inside a larger expression needs an immediately invoked closure.
    fn statement(&mut self, f: &Form, tail: bool) -> Result<()> {
        self.with_origin(f, |emitter| emitter.emit_statement(f, tail))
    }
    fn emit_statement(&mut self, f: &Form, tail: bool) -> Result<()> {
        let head = if f.raw() == "(" {
            f.children.first()
        } else {
            None
        };
        let args = if head.is_some() {
            &f.children[1..]
        } else {
            &[]
        };
        match head.map(|h| h.raw()) {
            Some("export-type") => {
                return Err(self.err(
                    f,
                    "export-type belongs before the module's final expression",
                ));
            }
            Some("let") => {
                let (bindings, body) = args
                    .split_first()
                    .ok_or_else(|| self.err(f, "let expects a binding vector"))?;
                let scope = self.locals.len();
                self.margin();
                self.write("do\n");
                self.indent += 1;
                self.bindings(bindings)?;
                self.body(body, tail)?;
                self.indent -= 1;
                self.margin();
                self.write("end\n");
                self.locals.truncate(scope);
            }
            Some("do") => self.body(args, tail)?,
            Some("if" | "when") => {
                let (cond, yes) = args
                    .split_first()
                    .ok_or_else(|| self.err(f, "conditional needs a test"))?;
                let is_if = f.is_call("if");
                if is_if {
                    self.arity(head.unwrap(), args, 3)?;
                }
                self.margin();
                self.mark(cond, "if ");
                self.expr(cond)?;
                self.write(" then\n");
                self.scoped_body(if is_if { &yes[..1] } else { yes }, tail)?;
                if is_if || tail {
                    self.margin();
                    self.write("else\n");
                    self.scoped_body(if is_if { &yes[1..] } else { &[] }, tail)?;
                }
                self.margin();
                self.write("end\n");
            }
            Some("cond") => self.conditional(f, args, tail)?,
            Some("while" | "doseq" | "each-kv") => {
                let (spec, body) = args
                    .split_first()
                    .ok_or_else(|| self.err(f, "loop needs a binding or condition"))?;
                let scope = self.locals.len();
                self.margin();
                if f.is_call("while") {
                    self.mark(spec, "while ");
                    self.expr(spec)?;
                } else {
                    let parts = self.sequence(spec, "[")?;
                    let pairs = f.is_call("each-kv");
                    self.arity(spec, parts, if pairs { 3 } else { 2 })?;
                    let (collection, names) = parts.split_last().unwrap();
                    let mut bindings = Vec::new();
                    self.mark(collection, if pairs { "for " } else { "for _, " });
                    for n in names {
                        if !bindings.is_empty() {
                            self.write(", ");
                        }
                        let var = self.binding(n)?;
                        self.mark(n, &var);
                        bindings.push((n.raw().to_owned(), var));
                    }
                    self.write(if pairs { " in next, " } else { " in ipairs(" });
                    self.expr(collection)?;
                    if !pairs {
                        self.write(")");
                    }
                    self.locals.extend(bindings);
                }
                self.write(" do\n");
                self.scoped_body(body, false)?;
                self.margin();
                self.write("end\n");
                self.locals.truncate(scope);
                if tail {
                    self.margin();
                    self.write("return nil\n");
                }
            }
            Some("set!") => {
                self.arity(head.unwrap(), args, 2)?;
                self.margin();
                self.place(&args[0])?;
                self.write(" = ");
                self.expr(&args[1])?;
                self.write(";\n");
                if tail {
                    self.margin();
                    self.write("return nil\n");
                }
            }
            Some("defn") => {
                return Err(self.err(f, "defn must precede the script's final expression"));
            }
            _ => {
                self.margin();
                if tail {
                    self.write("return ");
                    self.expr(f)?;
                } else if self.ordinary_call(f) {
                    self.call(f)?;
                } else {
                    self.write("local _ = ");
                    self.expr(f)?;
                }
                self.write(";\n");
            }
        }
        Ok(())
    }
    fn conditional(&mut self, f: &Form, args: &[Form], tail: bool) -> Result<()> {
        if args.is_empty() || !args.len().is_multiple_of(2) {
            return Err(self.err(f, "cond expects test/expression pairs"));
        }
        for (i, pair) in args.as_chunks::<2>().0.iter().enumerate() {
            let fallback = pair[0].raw() == ":else";
            if fallback && i * 2 + 2 != args.len() {
                return Err(self.err(&pair[0], ":else must come last"));
            }
            if fallback && i == 0 {
                return self.statement(&pair[1], tail);
            }
            self.margin();
            if fallback {
                self.write("else\n");
            } else {
                self.mark(&pair[0], if i == 0 { "if " } else { "elseif " });
                self.expr(&pair[0])?;
                self.write(" then\n");
            }
            self.scoped_body(&pair[1..], tail)?;
        }
        if args[args.len() - 2].raw() != ":else" && tail {
            self.margin();
            self.write("else\n");
            self.scoped_body(&[], true)?;
        }
        self.margin();
        self.write("end\n");
        Ok(())
    }
    fn bindings(&mut self, spec: &Form) -> Result<()> {
        let mut forms = self.sequence(spec, "[")?;
        while !forms.is_empty() {
            self.let_binding(spec, &mut forms)?;
        }
        Ok(())
    }
    fn let_binding<'b>(
        &mut self,
        spec: &Form,
        forms: &mut &'b [Form],
    ) -> Result<(&'b Form, &'b Form)> {
        let hint = self.annotation(forms)?;
        let [pat, init, rest @ ..] = *forms else {
            return Err(self.err(spec, "let needs binding/value pairs"));
        };
        let original_binding = self
            .loading
            .as_ref()
            .filter(|state| state.tracks(spec))
            .map(|_| {
                let safe =
                    pat.raw() != "{" && reload::replayable(init, self.resolve("require").is_none());
                (
                    self.locals.len(),
                    safe,
                    self.resolve(init.raw()).map(str::to_owned),
                )
            });
        self.margin();
        self.mark(init, "local ");
        if pat.raw() == "{" {
            let [keys, bindings] = pat.children.as_slice() else {
                return Err(self.err(pat, "expected {:keys [...]}"));
            };
            if keys.raw() != ":keys" {
                return Err(self.err(keys, "expected :keys"));
            }
            let vars = self.sequence(bindings, "[")?;
            let tmp = self.fresh("row_value".to_owned());
            self.write(&tmp);
            if let Some(h) = hint {
                self.write(": ");
                self.ty(h)?;
            }
            self.write(" = ");
            self.expr(init)?;
            self.write(";\n");
            let mut seen = HashSet::new();
            for v in vars {
                if !seen.insert(v.raw()) {
                    return Err(self.err(v, "duplicate :keys binding"));
                }
                self.margin();
                self.mark(v, "local ");
                self.declare(v)?;
                self.write(" = ");
                self.write(&tmp);
                self.mark(v, &format!("[\"{}\"]", v.raw()));
                self.write(";\n");
            }
        } else {
            let var = self.binding(pat)?;
            self.mark(pat, &var);
            if let Some(h) = hint {
                self.write(": ");
                self.ty(h)?;
            }
            self.write(" = ");
            self.expr(init)?;
            self.write(";\n");
            self.locals.push((pat.raw().to_owned(), var));
        }
        if let (Some((start, safe, alias)), Some(state)) = (original_binding, &mut self.loading) {
            state.declare(&self.locals[start..], safe, alias);
        }
        *forms = rest;
        Ok((pat, init))
    }
    fn place(&mut self, f: &Form) -> Result<()> {
        if f.is_call("get")
            || (f.raw() == "(" && f.children.first().is_some_and(|h| h.raw().starts_with(':')))
        {
            return self.expr(f);
        }
        if self.resolve(f.raw().split('.').next().unwrap()).is_none() {
            return Err(self.err(f, "assignment expects a local or table field"));
        }
        if (self.references.is_some() || self.loading.is_some())
            && let Some(local) = self.resolve(f.raw()).map(str::to_owned)
        {
            if let Some(log) = &mut self.references {
                log.writes.insert(local.clone());
            }
            if let Some(state) = &mut self.loading {
                state.unstable.insert(local);
            }
        }
        self.symbol(f)
    }

    fn expr(&mut self, f: &Form) -> Result<()> {
        self.with_origin(f, |emitter| emitter.emit_expr(f))
    }
    fn emit_expr(&mut self, f: &Form) -> Result<()> {
        match f.raw() {
            "(" => self.list(f),
            "[" => {
                self.mark(f, "{");
                self.args(&f.children)?;
                self.write("}");
                Ok(())
            }
            "{" => {
                if let Some(state) = &mut self.loading
                    && std::ptr::eq(f, state.exports)
                {
                    state.scope = self.locals.clone();
                }
                self.mark(f, "{");
                let mut seen = HashSet::new();
                for (i, pair) in f.children.chunks(2).enumerate() {
                    let [k, v] = pair else {
                        return Err(self.err(&pair[0], "map needs key/value pairs"));
                    };
                    if !seen.insert(k.raw()) {
                        return Err(self.err(k, "duplicate map key"));
                    }
                    if i > 0 {
                        self.write(", ");
                    }
                    self.field_decl(k)?;
                    self.write(" = ");
                    self.expr(v)?;
                }
                self.write("}");
                Ok(())
            }
            s if s.starts_with(':') => {
                let key = self.key(f)?;
                self.mark(f, &format!("\"{key}\""));
                Ok(())
            }
            s if s.starts_with('"') || matches!(s, "true" | "false" | "nil") => {
                self.mark(f, s);
                Ok(())
            }
            s if s.parse::<f64>().is_ok_and(|n| n.is_finite()) => {
                let n: f64 = s.parse().unwrap();
                self.mark(f, &n.to_string());
                Ok(())
            }
            _ => self.symbol(f),
        }
    }
    fn args(&mut self, args: &[Form]) -> Result<()> {
        for (i, x) in args.iter().enumerate() {
            if i > 0 {
                self.write(", ");
            }
            self.expr(x)?;
        }
        Ok(())
    }
    fn prefix(&mut self, f: &Form) -> Result<()> {
        if f.raw() == "("
            || !name(f.raw().split('.').next().unwrap())
            || matches!(f.raw(), "true" | "false" | "nil")
        {
            self.write("(");
            self.expr(f)?;
            self.write(")");
        } else {
            self.symbol(f)?;
        }
        Ok(())
    }
    fn ordinary_call(&self, f: &Form) -> bool {
        f.raw() == "("
            && f.children.first().is_some_and(|h| {
                !(h.raw().starts_with(':')
                    || matches!(
                        h.raw(),
                        "get"
                            | "fn"
                            | "let"
                            | "do"
                            | "if"
                            | "when"
                            | "while"
                            | "doseq"
                            | "each-kv"
                            | "set!"
                            | "cond"
                            | "+"
                            | "-"
                            | "*"
                            | "/"
                            | "%"
                            | "="
                            | "not="
                            | "<"
                            | ">"
                            | "<="
                            | ">="
                            | "and"
                            | "or"
                            | "not"
                            | "len"
                            | "str"
                    ))
            })
    }
    fn call(&mut self, f: &Form) -> Result<()> {
        let (head, args) = f
            .children
            .split_first()
            .ok_or_else(|| self.err(f, "empty call"))?;
        self.prefix(head)?;
        self.write("(");
        self.args(args)?;
        self.write(")");
        Ok(())
    }
    fn list(&mut self, f: &Form) -> Result<()> {
        let (head, args) = f
            .children
            .split_first()
            .ok_or_else(|| self.err(f, "empty call"))?;
        match head.raw() {
            "export-type" => {
                return Err(self.err(f, "export-type belongs at module scope"));
            }
            "if" => {
                self.arity(head, args, 3)?;
                self.mark(head, "(if ");
                self.expr(&args[0])?;
                self.write(" then ");
                self.expr(&args[1])?;
                self.write(" else ");
                self.expr(&args[2])?;
                self.write(")");
            }
            "fn" => {
                self.mark(head, "function");
                self.function(f, args, None, false)?;
            }
            "let" | "do" | "when" | "cond" | "set!" | "while" | "doseq" | "each-kv" => {
                self.write("(function()\n");
                self.indent += 1;
                self.statement(f, true)?;
                self.indent -= 1;
                self.margin();
                self.write("end)()");
            }
            "get" => {
                self.arity(head, args, 2)?;
                self.prefix(&args[0])?;
                self.mark(head, "[");
                self.expr(&args[1])?;
                self.write("]");
            }
            s if s.starts_with(':') => {
                self.arity(head, args, 1)?;
                let k = self.key(head)?;
                self.prefix(&args[0])?;
                self.mark(
                    head,
                    &if is_field(k) {
                        format!(".{k}")
                    } else {
                        format!("[\"{k}\"]")
                    },
                );
            }
            "len" | "not" => {
                self.arity(head, args, 1)?;
                self.mark(head, if head.raw() == "len" { "(#" } else { "(not " });
                self.expr(&args[0])?;
                self.write(")");
            }
            "+" | "-" | "*" | "/" | "%" | "=" | "not=" | "<" | ">" | "<=" | ">=" | "and" | "or" => {
                let op = match head.raw() {
                    "=" => "==",
                    "not=" => "~=",
                    other => other,
                };
                let unary = op == "-" && args.len() == 1;
                if !unary && args.len() < 2 {
                    return Err(self.err(head, "operator needs at least two operands"));
                }
                if matches!(op, "==" | "~=" | "<" | ">" | "<=" | ">=") {
                    self.arity(head, args, 2)?;
                }
                self.write("(");
                if unary {
                    self.mark(head, "-");
                    self.write(" ");
                }
                for (i, x) in args.iter().enumerate() {
                    if i > 0 {
                        self.write(" ");
                        self.mark(head, op);
                        self.write(" ");
                    }
                    self.expr(x)?;
                }
                self.write(")");
            }
            "str" => {
                if args.is_empty() {
                    self.mark(head, "\"\"");
                } else {
                    self.write("(");
                    for (i, x) in args.iter().enumerate() {
                        if i > 0 {
                            self.write(" .. ");
                        }
                        self.mark(head, "tostring(");
                        self.expr(x)?;
                        self.write(")");
                    }
                    self.write(")");
                }
            }
            _ => self.call(f)?,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn authored_definitions_match_luau_debug_lines_for_functions_on_the_same_source_line() {
        use mlua::{Function, Lua, Table};
        use std::path::Path;
        let source = r#"(defn ^number inc "Add one." [^number x] (+ x 1))
(let [pair [(fn [] "a") (fn [] "b")] maker (fn [x] (fn [] x))]
  {:inc inc :a (get pair 1) :b (get pair 2) :made (maker 2)})"#;
        let (generated, _) = super::compile_with_sources(
            Path::new("definitions.clj"),
            source,
            &super::SourceFiles::default(),
        )
        .unwrap();
        let vm = Lua::new();
        let exports = vm.load(&generated.text).eval::<Table>().unwrap();
        let find = |name: &str| {
            let line = exports
                .get::<Function>(name)
                .unwrap()
                .info()
                .line_defined
                .unwrap();
            generated
                .definitions
                .iter()
                .find(|d| d.generated_line == line)
                .unwrap()
        };
        let inc = find("inc");
        assert_eq!((inc.line, inc.column), (1, 1));
        assert_eq!(inc.params, "[^number x]");
        assert_eq!(inc.return_hint.as_deref(), Some("^number"));
        assert_eq!(inc.doc.as_deref(), Some("Add one."));
        assert_eq!(inc.source, source.lines().next().unwrap());
        assert_eq!(find("a").source, r#"(fn [] "a")"#);
        assert_eq!(find("b").source, r#"(fn [] "b")"#);
        assert!(find("b").doc.is_none());
        assert_eq!(find("made").source, "(fn [] x)");
    }

    #[test]
    fn macro_generated_wrapper_does_not_claim_its_anchors_definition() {
        use mlua::{Function, Lua};
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("macros.clj"),
            r#"{:wrap (fn [s call]
                    (let [inner (get call.items 2)]
                      (s.list inner [(s.symbol inner "fn") (s.vector inner []) inner])))}"#,
        )
        .unwrap();
        let source = r#"(require-macros "./macros" [wrap])
(wrap (fn [] 5))"#;
        let (generated, _) = super::compile_with_sources(
            &dir.path().join("entry.clj"),
            source,
            &super::SourceFiles::default(),
        )
        .unwrap();
        let vm = Lua::new();
        let wrapper = vm.load(&generated.text).eval::<Function>().unwrap();
        let inner = wrapper.call::<Function>(()).unwrap();
        assert_eq!(generated.definitions.len(), 1);
        let definition = &generated.definitions[0];
        assert_eq!(definition.source, "(fn [] 5)");
        assert_eq!(inner.info().line_defined, Some(definition.generated_line));
        assert_ne!(wrapper.info().line_defined, Some(definition.generated_line));
    }

    #[test]
    fn implicit_nil_diagnostics_point_to_the_enclosing_source_form() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("implicit.clj");
        for form in [
            "(when pred 4)",
            "(cond pred 4)",
            "(set! x 2)",
            "(while pred (set! x 2))",
            "(do)",
        ] {
            let source = format!("(defn ^number f [^boolean pred ^number x]\n  {form})\nf");
            std::fs::write(&path, &source).unwrap();
            let error = crate::check_file(&path).unwrap_err();
            assert!(error.contains("implicit.clj:2:3: TypeError"), "{error}");
            assert!(
                error.contains(&format!("  {form})\n  {}", "^".repeat(form.len()))),
                "{error}"
            );
        }
    }
}
