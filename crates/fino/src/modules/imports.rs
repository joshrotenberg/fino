//! Recognize only direct, static imports. Table fields and type names called
//! `require` are ordinary data and never participate in dependency discovery.
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use super::SourceFiles;

use full_moon::{
    LuaVersion,
    ast::{self, Call, Expression, FunctionArgs, Prefix, Suffix, Var},
    node::Node,
    tokenizer::{Position, StringLiteralQuoteType, TokenReference, TokenType},
    visitors::Visitor,
};

#[derive(Default)]
struct Finder<'a> {
    files: Option<&'a SourceFiles>,
    sites: BTreeMap<usize, ImportSite>,
    shadowed: Vec<Range<usize>>,
    first_require_write: Option<usize>,
    conditional: Vec<Range<usize>>,
    untyped_package: bool,
    immediate_functions: BTreeSet<usize>,
    deferred_scope: Vec<bool>,
    bundle: bool,
    error: Option<(Range<usize>, String)>,
}

pub(crate) struct ImportSite {
    pub literal: Range<usize>,
    pub spec: String,
    pub deferred: bool,
}

fn is_require(name: &TokenReference) -> bool {
    matches!(name.token_type(), TokenType::Identifier { identifier } if identifier.as_str() == "require")
}

// Full Moon retains the source spelling of strings. Use the VM's escape
// semantics for quoted literals that need decoding. Only a checked string
// token (without its surrounding trivia) is ever used to construct this chunk.
fn path_text(token: &TokenReference) -> Result<String, String> {
    let TokenType::StringLiteral {
        literal,
        quote_type,
        ..
    } = token.token_type()
    else {
        return Err("require expects a single literal relative path".to_owned());
    };
    let raw = literal.as_str();
    if *quote_type == StringLiteralQuoteType::Brackets {
        let raw = raw
            .strip_prefix("\r\n")
            .or_else(|| raw.strip_prefix('\n'))
            .unwrap_or(raw);
        return Ok(raw.replace("\r\n", "\n"));
    }
    if !raw.contains('\\') {
        return Ok(raw.to_owned());
    }
    let delimiter = match quote_type {
        StringLiteralQuoteType::Double => b'"',
        StringLiteralQuoteType::Single => b'\'',
        _ => return Err("unsupported module string literal".to_owned()),
    };
    let mut bytes = raw.bytes();
    while let Some(byte) = bytes.next() {
        if byte == delimiter || (byte == b'\\' && bytes.next().is_none()) {
            return Err("invalid quoted module path".to_owned());
        }
    }
    mlua::Lua::new()
        .load(format!("return {}", token.token()))
        .eval::<String>()
        .map_err(|e| format!("invalid literal module path: {e}"))
}

// A local becomes visible after the full initializer; a recursive local
// function becomes visible in its body (after signature annotations).
fn first_local_require(block: &ast::Block) -> Option<Position> {
    for stmt in block.stmts() {
        match stmt {
            ast::Stmt::LocalAssignment(local) if local.names().iter().any(is_require) => {
                return stmt.end_position();
            }
            ast::Stmt::ConstAssignment(local) if local.names().iter().any(is_require) => {
                return stmt.end_position();
            }
            ast::Stmt::LocalFunction(local) if is_require(local.name()) => {
                return Some(function_body_start(local.body()));
            }
            ast::Stmt::ConstFunction(local) if is_require(local.name()) => {
                return Some(function_body_start(local.body()));
            }
            _ => {}
        }
    }
    None
}

fn function_body_start(body: &ast::FunctionBody) -> Position {
    body.block()
        .start_position()
        .unwrap_or_else(|| body.end_token().token().start_position())
}

fn unparenthesized(mut expression: &Expression) -> &Expression {
    while let Expression::Parentheses {
        expression: inner, ..
    } = expression
    {
        expression = inner;
    }
    expression
}

impl Finder<'_> {
    fn record_require_write(&mut self, offset: usize) {
        self.first_require_write = Some(
            self.first_require_write
                .map_or(offset, |first| first.min(offset)),
        );
    }

    fn hide(&mut self, region: Option<(Position, Position)>) {
        if let Some((start, end)) = region {
            self.shadowed.push(start.bytes()..end.bytes());
        }
    }

    fn conditional(&mut self, boundary: Option<(Position, Position)>) {
        if self.untyped_package
            && let Some((start, end)) = boundary
        {
            self.conditional.push(start.bytes()..end.bytes());
        }
    }

    fn check_unknown_import(&self, path: &str, offset: usize) -> bool {
        let standard = crate::stdlib::standard_namespace(path).is_some();
        if !self.untyped_package {
            return standard;
        }
        // Legacy packages may probe undeclared dependencies in guarded or deferred code.
        (standard || !path.starts_with('@'))
            && !self.deferred_scope.last().copied().unwrap_or(false)
            && !self.conditional.iter().any(|range| range.contains(&offset))
    }

    fn visible_require(&self, name: &TokenReference) -> bool {
        is_require(name)
            && !self
                .shadowed
                .iter()
                .any(|range| range.contains(&name.token().start_position().bytes()))
    }

    fn reject(&mut self, name: &TokenReference, message: &str) {
        if self.bundle && self.error.is_none() {
            let token = name.token();
            self.error = Some((
                token.start_position().bytes()..token.end_position().bytes(),
                message.to_owned(),
            ));
        }
    }

    fn call(&mut self, prefix: &Prefix, suffix: Option<&Suffix>) {
        if let Prefix::Expression(expression) = prefix
            && matches!(suffix, Some(Suffix::Call(Call::AnonymousCall(_))))
            && let Expression::Function(function) = unparenthesized(expression)
        {
            self.immediate_functions
                .insert(function_body_start(function.body()).bytes());
        }
        let Prefix::Name(name) = prefix else { return };
        if !self.visible_require(name) {
            return;
        }
        let arg = match suffix {
            Some(Suffix::Call(Call::AnonymousCall(args))) => match args.as_ref() {
                FunctionArgs::String(arg) => Some(arg),
                FunctionArgs::Parentheses { arguments, .. } if arguments.len() == 1 => {
                    match arguments.iter().next().map(unparenthesized) {
                        Some(Expression::String(arg)) => Some(arg),
                        _ => None,
                    }
                }
                _ => None,
            },
            _ => None,
        };
        let Some(arg) = arg else {
            self.reject(
                name,
                "bundled require expects one literal relative path or module name",
            );
            return;
        };
        match path_text(arg) {
            Ok(path)
                if path.starts_with("./")
                    || path.starts_with("../")
                    || crate::stdlib::Module::named(&path).is_some()
                    || self.files.is_some_and(|files| files.declares(&path))
                    || self.check_unknown_import(&path, arg.token().start_position().bytes()) =>
            {
                let token = arg.token();
                let span = token.start_position().bytes()..token.end_position().bytes();
                self.sites.insert(
                    span.start,
                    ImportSite {
                        literal: span,
                        spec: path,
                        deferred: self.deferred_scope.last().copied().unwrap_or(false),
                    },
                );
            }
            Ok(_) => self.reject(
                arg,
                "bundled require expects a relative ./ or ../ path, a built-in or a declared module name",
            ),
            Err(error) => self.reject(arg, &error),
        }
    }
}

impl Visitor for Finder<'_> {
    fn visit_assignment(&mut self, node: &ast::Assignment) {
        if node
            .variables()
            .iter()
            .any(|v| matches!(v, Var::Name(n) if self.visible_require(n)))
            && let Some(end) = node.end_position()
        {
            self.record_require_write(end.bytes());
        }
    }

    fn visit_block(&mut self, block: &ast::Block) {
        self.hide(first_local_require(block).zip(block.end_position()));
    }

    fn visit_if(&mut self, node: &ast::If) {
        self.conditional(node.block().range());
        if let Some(block) = node.else_block() {
            self.conditional(block.range());
        }
    }

    fn visit_else_if(&mut self, node: &ast::ElseIf) {
        self.conditional(node.range());
    }

    fn visit_while(&mut self, node: &ast::While) {
        self.conditional(node.block().range());
    }

    fn visit_expression(&mut self, expression: &Expression) {
        match expression {
            Expression::BinaryOperator {
                binop: ast::BinOp::And(_) | ast::BinOp::Or(_),
                rhs,
                ..
            } => {
                self.conditional(rhs.range());
            }
            Expression::IfExpression(branch) => {
                self.conditional(branch.if_expression().range());
                self.conditional(branch.else_expression().range());
                for branch in branch.else_if_expressions().into_iter().flatten() {
                    self.conditional(branch.range());
                }
            }
            _ => (),
        }
    }

    fn visit_repeat(&mut self, node: &ast::Repeat) {
        self.conditional(node.range());
        // The repeat body's locals also scope over its until condition.
        if first_local_require(node.block()).is_some() {
            self.hide(node.until().range());
        }
    }

    fn visit_function_body(&mut self, node: &ast::FunctionBody) {
        let immediate = self
            .immediate_functions
            .contains(&function_body_start(node).bytes());
        let outer_deferred = self.deferred_scope.last().copied().unwrap_or(false);
        self.deferred_scope.push(outer_deferred || !immediate);
        if node
            .parameters()
            .iter()
            .any(|p| matches!(p, ast::Parameter::Name(n) if is_require(n)))
        {
            self.hide(node.block().range());
        }
    }

    fn visit_function_body_end(&mut self, _: &ast::FunctionBody) {
        self.deferred_scope.pop();
    }

    fn visit_function_call(&mut self, node: &ast::FunctionCall) {
        self.call(node.prefix(), node.suffixes().next());
    }

    fn visit_var_expression(&mut self, node: &ast::VarExpression) {
        self.call(node.prefix(), node.suffixes().next());
    }

    fn visit_var(&mut self, var: &Var) {
        if let Var::Name(name) = var
            && self.visible_require(name)
        {
            self.reject(
                name,
                "bundled require must be called directly with a literal relative path or module name",
            );
        }
    }

    fn visit_function_name(&mut self, function: &ast::FunctionName) {
        if let Some(first) = function.names().iter().next()
            && self.visible_require(first)
        {
            self.reject(first, "cannot redefine the bundled require function");
            if function.names().len() == 1 && function.method_name().is_none() {
                self.record_require_write(first.token().end_position().bytes());
            }
        }
    }

    fn visit_numeric_for(&mut self, node: &ast::NumericFor) {
        self.conditional(node.block().range());
        if is_require(node.index_variable()) {
            self.hide(node.block().range());
        }
    }

    fn visit_generic_for(&mut self, node: &ast::GenericFor) {
        self.conditional(node.block().range());
        if node.names().iter().any(is_require) {
            self.hide(node.block().range());
        }
    }
}

fn scan<'a>(
    source: &str,
    bundle: bool,
    files: &'a SourceFiles,
    untyped_package: bool,
) -> Result<Finder<'a>, Box<full_moon::Error>> {
    let mut finder = Finder {
        bundle,
        files: Some(files),
        untyped_package,
        ..Finder::default()
    };
    if source.contains("require") {
        let ast = full_moon::parse_fallible(source, LuaVersion::luau())
            .into_result()
            .map_err(|errors| {
                Box::new(
                    errors
                        .into_iter()
                        .next()
                        .expect("parse error has a diagnostic"),
                )
            })?;
        finder.visit_ast(&ast);
    }
    Ok(finder)
}

type Sites = Vec<ImportSite>;

pub(crate) fn import_sites(
    source: &str,
    files: &SourceFiles,
    untyped_package: bool,
) -> Result<Sites, Box<full_moon::Error>> {
    let mut finder = scan(source, false, files, untyped_package)?;
    if let Some(write) = finder.first_require_write {
        // A deferred call can run after a global write even if it appears first.
        // Let Luau check such calls: their string argument might be ordinary data.
        finder.sites.retain(|_, site| {
            !(site.deferred || site.literal.start >= write)
                || crate::stdlib::standard_namespace(&site.spec).is_none()
                || crate::stdlib::Module::named(&site.spec).is_some()
        });
    }
    Ok(finder.sites.into_values().collect())
}

pub(crate) fn bundle_imports(
    source: &str,
    files: &SourceFiles,
) -> Result<Sites, (Range<usize>, String)> {
    let finder = scan(source, true, files, false).map_err(|error| {
        let (start, end) = error.range();
        (
            start.bytes()..end.bytes(),
            error.error_message().into_owned(),
        )
    })?;
    match finder.error {
        Some(error) => Err(error),
        None => Ok(finder.sites.into_values().collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unconverted_import_scanning_uses_only_luau_syntax() {
        assert!(
            import_sites(
                "local value <const> = require('./other')",
                &SourceFiles::default(),
                false
            )
            .is_err()
        );
        assert!(
            import_sites(
                "const value = require('./other')",
                &SourceFiles::default(),
                false
            )
            .is_ok()
        );
    }

    #[test]
    fn requires_inside_functions_are_deferred_until_the_function_is_called() {
        let source = r#"
            local eager = require("./eager")
            local init = (function() return require("./immediate") end)()
            return function()
                local deferred = require("./deferred")
                return (function() return require("./nested") end)()
            end
        "#;
        let sites = import_sites(source, &SourceFiles::default(), false).unwrap();
        let actual: Vec<_> = sites
            .iter()
            .map(|site| (site.spec.as_str(), site.deferred))
            .collect();
        assert_eq!(
            actual,
            [
                ("./eager", false),
                ("./immediate", false),
                ("./deferred", true),
                ("./nested", true),
            ],
        );
    }

    #[test]
    fn checker_tracks_global_requires_around_shadowed_scopes() {
        let source = r#"
            local function f(require)
                return function() return require("./ghost-parameter") end
            end
            do
                local alias, require = nil, require("./real-rhs")
                alias = require("./ghost-local")
            end
            for _, require in require("./real-iterator") do
                require("./ghost-loop")
            end
            for require = 1, require("./real-bound") do
                require("./ghost-counter")
            end
            repeat
                const require = require("./real-init")
                require("./ghost-const")
            until require("./ghost-condition")
            do
                local function require() return require("./ghost-recursion") end
                require("./ghost-after-function")
            end
            do
                const function require() return require("./ghost-const-recursion") end
                require("./ghost-after-const-function")
            end
            return require("./real-after").value
        "#;
        let sites = import_sites(source, &SourceFiles::default(), false).unwrap();
        assert_eq!(
            sites
                .iter()
                .map(|site| site.spec.as_str())
                .collect::<Vec<_>>(),
            [
                "./real-rhs",
                "./real-iterator",
                "./real-bound",
                "./real-init",
                "./real-after"
            ],
        );
        for site in sites {
            assert_eq!(&source[site.literal], format!("{:?}", site.spec));
        }
    }
}
