//! Experimental source conversion from a Lua subset to Luau. This crate
//! parses and emits source without a Lua or Luau virtual machine.

use std::{borrow::Cow, fmt, ops::Range, str::FromStr};

use full_moon::{
    LuaVersion,
    ast::{BinOp, Expression, Field, Index, LocalAssignment, UnOp},
    tokenizer::{StringLiteralQuoteType, Token, TokenReference, TokenType},
    visitors::Visitor,
};
use serde::Serialize;

mod graph;
mod libraries;

pub use graph::{ConvertedGraph, GraphError, GraphModule, GraphSource, convert_graph};
pub use libraries::BUILTIN_LIBRARIES;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dialect {
    Lua51,
    Lua54,
}

impl FromStr for Dialect {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "lua51" => Ok(Self::Lua51),
            "lua54" => Ok(Self::Lua54),
            _ => Err("expected lua51 or lua54"),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ConvertedModule {
    pub luau: String,
    pub source_map: SourceMap,
    /// The text that conversion added, in source order: where in the source
    /// each piece went in, and how many bytes it is. Everything else in
    /// `luau` is as long as the source text it replaces.
    #[serde(skip)]
    pub insertions: Vec<(usize, usize)>,
}

impl ConvertedModule {
    /// The offset in the source that an offset in `luau` stands for. An
    /// offset inside added text stands for the place where the text went in.
    pub fn source_offset(&self, generated: usize) -> usize {
        source_offset(&self.insertions, generated)
    }
}

/// [`ConvertedModule::source_offset`] for a module's `insertions` alone.
pub fn source_offset(insertions: &[(usize, usize)], generated: usize) -> usize {
    let mut added = 0;
    for &(at, length) in insertions {
        if generated < at + added {
            break;
        }
        if generated < at + added + length {
            return at;
        }
        added += length;
    }
    generated - added
}

/// Lowerings preserve line numbers. They preserve byte offsets as well,
/// except after a guard added around a library fill-in. Map an offset in the
/// generated text back with [`ConvertedModule::source_offset`].
#[derive(Debug, Serialize)]
pub struct SourceMap {
    pub path: String,
    pub generated_start: usize,
    pub generated_end: usize,
    pub original_start: usize,
}

#[derive(Debug)]
pub struct Diagnostic {
    pub message: String,
    pub span: Range<usize>,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Diagnostic {}

/// Return the dialect selected by a Fino marker after an optional shebang.
pub fn marked_dialect(source: &str) -> Option<Dialect> {
    dialect_marker(source).map(|(dialect, _)| dialect)
}

fn dialect_marker(source: &str) -> Option<(Dialect, Range<usize>)> {
    let after_shebang = &source[shebang_end(source).unwrap_or(0)..];
    let leading = after_shebang.trim_start();
    let line = leading.split(['\r', '\n']).next()?.trim_end();
    let dialect = line.strip_prefix("-- fino: ")?.parse().ok()?;
    let start = source.len() - leading.len();
    Some((dialect, start..start + line.len()))
}

fn shebang_end(source: &str) -> Option<usize> {
    source
        .starts_with("#!")
        .then(|| source.find(['\r', '\n']).unwrap_or(source.len()))
}

/// Convert one source module using the selected input grammar and Luau
/// runtime semantics. Import names remain relative to the supplied host. A
/// Fino dialect marker becomes a marker for emitted Luau in the output.
pub fn convert_module(
    path: &str,
    source: &str,
    dialect: Dialect,
) -> Result<ConvertedModule, Diagnostic> {
    // The input parser treats only LF as a line break. Reject bare CR rather
    // than allowing a Lua line comment to swallow source or emit a false map.
    let bytes = source.as_bytes();
    if let Some(offset) = bytes.iter().enumerate().find_map(|(index, &byte)| {
        (byte == b'\r' && bytes.get(index + 1) != Some(&b'\n')).then_some(index)
    }) {
        return Err(Diagnostic {
            message: "bare CR line endings are unsupported; use LF or CRLF".to_owned(),
            span: offset..offset + 1,
        });
    }
    let version = match dialect {
        Dialect::Lua51 => LuaVersion::lua51(),
        Dialect::Lua54 => LuaVersion::lua54(),
    };
    let ast = parse(source, version, "could not parse Lua")?;
    let mut lowering = Lowering {
        dialect,
        edits: Vec::new(),
        diagnostic: None,
    };
    lowering.visit_ast(&ast);
    let (guarded, library_write) = libraries::check(&ast);
    // Report whichever problem comes first in the source.
    let diagnostic = match (lowering.diagnostic, library_write) {
        (Some(first), Some(second)) if second.span.start < first.span.start => Some(second),
        (first, second) => first.or(second),
    };
    if let Some(diagnostic) = diagnostic {
        return Err(diagnostic);
    }
    let mut luau = source.to_owned();
    for (span, replacement) in lowering.edits {
        luau.replace_range(span, &replacement);
    }
    if let Some(end) = shebang_end(source) {
        // Keep source offsets and avoid turning emitted .luau modules into scripts.
        luau.replace_range(..end, &" ".repeat(end));
    }
    if let Some((_, marker)) = dialect_marker(source) {
        let directive = format!("{:width$}", "-- fino: aot", width = marker.len());
        luau.replace_range(marker, &directive);
    }
    // A fill-in such as `table.unpack = table.unpack or unpack` assigns only
    // when the member is missing. Luau's own library has it and is read-only.
    // The guard keeps every line where it was. It goes in last and from the
    // end of the source, so that the offsets used above still hold.
    let mut insertions = Vec::new();
    for (statement, member) in guarded {
        insertions.push((statement.start, format!("if not {member} then ")));
        // The space keeps `end` apart from a statement that follows directly.
        insertions.push((statement.end, " end ".to_owned()));
    }
    insertions.sort_by_key(|(at, _)| *at);
    for (at, text) in insertions.iter().rev() {
        luau.insert_str(*at, text);
    }
    parse(&luau, LuaVersion::luau(), "unsupported Luau syntax")?;
    Ok(ConvertedModule {
        luau,
        source_map: SourceMap {
            path: path.to_owned(),
            generated_start: 1,
            generated_end: source.lines().count().max(1),
            original_start: 1,
        },
        insertions: insertions
            .into_iter()
            .map(|(at, text)| (at, text.len()))
            .collect(),
    })
}

fn parse(
    source: &str,
    version: LuaVersion,
    context: &str,
) -> Result<full_moon::ast::Ast, Diagnostic> {
    full_moon::parse_fallible(source, version)
        .into_result()
        .map_err(|errors| {
            let error = &errors[0];
            let (start, end) = error.range();
            Diagnostic {
                message: format!("{context}: {}", error.error_message()),
                span: start.bytes()..end.bytes(),
            }
        })
}

struct Lowering {
    dialect: Dialect,
    edits: Vec<(Range<usize>, Cow<'static, str>)>,
    diagnostic: Option<Diagnostic>,
}

pub(crate) fn token_span(token: &Token) -> Range<usize> {
    token.start_position().bytes()..token.end_position().bytes()
}

impl Lowering {
    fn reject(&mut self, token: &Token, message: &str) {
        self.diagnostic.get_or_insert_with(|| Diagnostic {
            message: message.to_owned(),
            span: token_span(token),
        });
    }

    fn replace(&mut self, token: &TokenReference, replacement: &'static str) {
        let span = token_span(token.token());
        debug_assert_eq!(span.len(), replacement.len());
        self.edits.push((span, Cow::Borrowed(replacement)));
    }

    fn check_literal_pairs_key(&mut self, expression: &Expression) {
        if self.dialect == Dialect::Lua54
            && let Expression::String(key) = expression
            && let TokenType::StringLiteral { literal, .. } = key.token_type()
            && literal.as_str() == "__pairs"
        {
            self.reject(key.token(), "the Lua __pairs metamethod is unsupported");
        }
    }
}

impl Visitor for Lowering {
    fn visit_string_literal(&mut self, token: &Token) {
        if self.dialect != Dialect::Lua51 {
            return;
        }
        let TokenType::StringLiteral {
            literal,
            quote_type,
            ..
        } = token.token_type()
        else {
            return;
        };
        let quote = match quote_type {
            StringLiteralQuoteType::Single => '\'',
            StringLiteralQuoteType::Double => '"',
            _ => return,
        };
        let literal = literal.as_str();
        if !literal.contains('\\') {
            return;
        }
        let mut chars = literal.char_indices();
        let mut lowered = String::new();
        let mut copy_from = 0;
        while let Some((offset, ch)) = chars.next() {
            if ch != '\\' {
                continue;
            }
            let Some((_, escaped)) = chars.next() else {
                break;
            };
            // Lua 5.1 discards the slash on unrecognized escapes. In Luau,
            // spellings such as \x and \z have their newer escape meanings.
            if escaped.is_ascii_digit()
                || matches!(
                    escaped,
                    'a' | 'b' | 'f' | 'n' | 'r' | 't' | 'v' | '\\' | '\'' | '"' | '\n' | '\r'
                )
            {
                continue;
            }
            if copy_from == 0 {
                lowered.push(quote);
            }
            lowered.push_str(&literal[copy_from..offset]);
            copy_from = offset + 1;
        }
        if copy_from != 0 {
            lowered.push_str(&literal[copy_from..]);
            lowered.push(quote);
            // Pad after the closing quote to keep following source offsets intact.
            let span = token_span(token);
            lowered.extend(std::iter::repeat_n(' ', span.len() - lowered.len()));
            self.edits.push((span, Cow::Owned(lowered)));
        }
    }

    fn visit_local_assignment(&mut self, assignment: &LocalAssignment) {
        let Some(attribute) = assignment.attributes().flatten().next() else {
            return;
        };
        let token = attribute.name().token();
        if !matches!(token.token_type(), TokenType::Identifier { identifier } if identifier.as_str() == "const")
        {
            self.reject(token, "unsupported Lua local attribute");
        } else if assignment.names().len() != 1 || assignment.equal_token().is_none() {
            self.reject(
                token,
                "only a single initialized <const> local is supported",
            );
        } else {
            self.replace(assignment.local_token(), "const");
            let (open, close) = attribute.brackets().tokens();
            self.replace(open, " ");
            self.replace(attribute.name(), "     ");
            self.replace(close, " ");
        }
    }

    fn visit_identifier(&mut self, token: &Token) {
        if self.dialect != Dialect::Lua54 {
            return;
        }
        if let TokenType::Identifier { identifier } = token.token_type() {
            match identifier.as_str() {
                "_ENV" => self.reject(token, "lexical _ENV is unsupported"),
                "__pairs" => self.reject(token, "the Lua __pairs metamethod is unsupported"),
                _ => {}
            }
        }
    }

    fn visit_expression(&mut self, expression: &Expression) {
        // Luau has no bitwise operators. Report them here because the Luau
        // validation parse cannot recover from `&` and `|` in an expression.
        let operator = match expression {
            Expression::BinaryOperator {
                binop:
                    BinOp::Ampersand(token)
                    | BinOp::Pipe(token)
                    | BinOp::Tilde(token)
                    | BinOp::DoubleLessThan(token)
                    | BinOp::DoubleGreaterThan(token),
                ..
            } => token,
            Expression::UnaryOperator {
                unop: UnOp::Tilde(token),
                ..
            } => token,
            _ => return,
        };
        self.reject(
            operator.token(),
            "Lua bitwise operators are unsupported; use the bit32 library",
        );
    }

    fn visit_field(&mut self, field: &Field) {
        if let Field::ExpressionKey { key, .. } = field {
            self.check_literal_pairs_key(key);
        }
    }

    fn visit_index(&mut self, index: &Index) {
        if let Index::Brackets { expression, .. } = index {
            self.check_literal_pairs_key(expression);
        }
    }

    fn visit_number(&mut self, token: &Token) {
        if self.dialect != Dialect::Lua54 {
            return;
        }
        if let TokenType::Number { text } = token.token_type()
            && loses_integer_precision(text.as_str())
        {
            self.reject(
                token,
                "integer literal is outside Luau's exact integer range",
            );
        }
    }
}

fn loses_integer_precision(text: &str) -> bool {
    let max = 1_u64 << 53;
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        hex.bytes().all(|byte| byte.is_ascii_hexdigit())
            && u64::from_str_radix(hex, 16).map_or(true, |number| number > max)
    } else {
        text.bytes().all(|byte| byte.is_ascii_digit())
            && text.parse::<u64>().map_or(true, |number| number > max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lua51_literal_lowering_preserves_source_extent_and_other_literals() {
        let source = r#"local changed = '\x41\z  x'; local escaped = "\\x41"; return [[\z x]]"#;
        let output = r#"local changed = 'x41z  x'  ; local escaped = "\\x41"; return [[\z x]]"#;
        let result = convert_module("legacy.lua", source, Dialect::Lua51).unwrap();
        assert_eq!(result.luau, output);
        assert_eq!(result.luau.len(), source.len());
        assert_eq!(result.luau.find("return"), source.find("return"));

        let lines = "local changed = \"\\x41\\\n\\z  x\"\nreturn changed";
        let result = convert_module("legacy.lua", lines, Dialect::Lua51).unwrap();
        assert_eq!(result.source_map.generated_end, 3);
        assert_eq!(result.luau.find("return"), lines.find("return"));
    }

    #[test]
    fn lua54_keeps_its_native_hex_and_whitespace_escapes() {
        let source = r#"return "\x41\z  x""#;
        let result = convert_module("modern.lua", source, Dialect::Lua54).unwrap();
        assert_eq!(result.luau, source);
    }

    #[test]
    fn replaces_syntax_and_keeps_byte_spans() {
        let source = "-- café <const>\nlocal key < const > = 'text <const>'\nreturn key";
        let result = convert_module("legacy.lua", source, Dialect::Lua54).unwrap();
        assert_eq!(result.luau.len(), source.len());
        assert_eq!(result.source_map.generated_end, 3);
        assert!(result.luau.starts_with("-- café <const>\nconst key"));
        assert!(result.luau.contains("'text <const>'"));
        assert_eq!(source.find("return"), result.luau.find("return"));
    }

    #[test]
    fn accepts_crlf_and_reports_bare_cr_before_the_parser_can_skip_lines() {
        let crlf = "-- fino: lua54\r\nlocal key <const> = 42\r\nreturn key\r\n";
        let result = convert_module("legacy.lua", crlf, Dialect::Lua54).unwrap();
        assert_eq!(result.source_map.generated_end, 3);
        assert!(result.luau.starts_with("-- fino: aot"));
        assert_eq!(result.luau.len(), crlf.len());
        assert!(result.luau.contains("\r\nconst key"));
        let cr = crlf.replace("\r\n", "\r");
        let error = convert_module("legacy.lua", &cr, Dialect::Lua54).unwrap_err();
        assert!(error.message.contains("bare CR line endings"));
        assert_eq!(error.span.start, cr.find('\r').unwrap());
    }

    #[test]
    fn recognizes_a_marker_after_a_shebang_and_preserves_physical_offsets() {
        for newline in ["\n", "\r\n"] {
            let source = [
                "#!/usr/bin/env lua",
                "  -- fino: lua54",
                "local n <const> = 42",
                "return n",
            ]
            .join(newline);
            assert_eq!(marked_dialect(&source), Some(Dialect::Lua54));
            let result = convert_module("shebang.lua", &source, Dialect::Lua54).unwrap();
            assert!(result.luau.lines().next().unwrap().trim().is_empty());
            assert_eq!(result.luau.lines().nth(1).unwrap().trim(), "-- fino: aot");
            assert_eq!(marked_dialect(&result.luau), None);
            assert_eq!(source.find("return"), result.luau.find("return"));
            assert_eq!(source.len(), result.luau.len());
            assert_eq!(result.source_map.generated_end, 4);
        }
    }

    #[test]
    fn reports_detectable_unsupported_features_at_the_original_token() {
        for (source, token) in [
            ("local _ENV = {}; return value", "_ENV"),
            ("local resource <close> = nil", "close"),
            ("return 9007199254740993", "9007199254740993"),
            ("return 0x20000000000001", "0x20000000000001"),
            ("return {__pairs = pairs}", "__pairs"),
            ("return {[\"__pairs\"] = pairs}", "\"__pairs\""),
            ("local mt = {}; mt['__pairs'] = pairs", "'__pairs'"),
            ("return 5 & 3", "&"),
            ("return 5 | 3", "|"),
            ("return 5 ~ 3", "~"),
            ("return 1 << 2", "<<"),
            ("return 8 >> 2", ">>"),
            ("return ~5", "~"),
            ("return f(1 | 2) ~= 3", "|"),
        ] {
            let error = convert_module("legacy.lua", source, Dialect::Lua54).unwrap_err();
            assert_eq!(&source[error.span], token);
        }
        assert!(convert_module("legacy.lua", "return 0x1e4", Dialect::Lua54).is_ok());
        assert!(convert_module("legacy.lua", "local _ENV = nil; return 1", Dialect::Lua51).is_ok());
        assert!(convert_module("legacy.lua", "return '__pairs'", Dialect::Lua54).is_ok());
        assert!(convert_module("legacy.lua", "return 1 ~= 2, '&|~'", Dialect::Lua54).is_ok());
    }

    #[test]
    fn reports_writes_to_builtin_libraries_that_run_when_the_module_loads() {
        for (source, at, message) in [
            (
                "function string.starts(s, p) end",
                "string.",
                "adding string.starts",
            ),
            (
                "function string:trim() end",
                "string:",
                "adding string.trim",
            ),
            (
                "local n = 1\nstring.trim2 = function() end",
                "string.",
                "adding string.trim2",
            ),
            (
                "math['tointeger'] = math.floor",
                "math[",
                "adding math.tointeger",
            ),
            (
                "table.insert = function() end",
                "table.",
                "assigning to the builtin table.insert",
            ),
            (
                "local t = {}\nt.x, os.exit = 1, error",
                "os.",
                "adding os.exit",
            ),
            (
                "local table = table\ntable.pack2 = table.pack",
                "table.",
                "adding table.pack2",
            ),
            ("M = {}\nM.x, string.y = 1, 2", "string.", "adding string.y"),
            (
                "string = string\nstring.x = 1",
                "string.",
                "adding string.x",
            ),
            (
                "table.unpack = table.unpack and unpack or nil",
                "table.",
                "assigning to the builtin table.unpack",
            ),
            (
                "table.unpack = unpack or table.unpack",
                "table.",
                "assigning to the builtin table.unpack",
            ),
        ] {
            let error = convert_module("legacy.lua", source, Dialect::Lua51).unwrap_err();
            assert!(error.message.starts_with(message), "{source}: {error}");
            assert!(
                error.message.contains("Fino's builtins are read-only"),
                "{error}"
            );
            let start = source.find(at).unwrap();
            assert_eq!(error.span, start..start + at.len() - 1, "{source}");
        }
        // The earlier problem is the one reported.
        let source = "string.x = 1\nreturn 5 & 3";
        let error = convert_module("legacy.lua", source, Dialect::Lua54).unwrap_err();
        assert_eq!(error.span, 0..6);
        // A name the module rebinds later still means the library here.
        let source = "string.x = 1\nstring = {}";
        let error = convert_module("legacy.lua", source, Dialect::Lua51).unwrap_err();
        assert_eq!(error.span, 0..6);
        for source in [
            // A local of the same name is the module's own table.
            "local string = {}\nfunction string.starts() end\nstring.trim = 1",
            "local function table() end\ntable.x = 1",
            // So is a global of that name once the module has assigned it.
            "table = {}\ntable.x = 1",
            "string = setmetatable({}, {__index = string})\nfunction string.starts() end",
            "function string() end\nstring.x = 1",
            "local function own() table = {} end\nown()\ntable.x = 1",
            "local table = table\ntable = {}\ntable.x = 1",
            // Code that reaches the environment may have rebound any name.
            "local t = getfenv(); t.table = {}\ntable.x = 1",
            "setfenv(1, {table = {}})\ntable.x = 1",
            "rawset(_G, 'table', {})\ntable.x = 1",
            "local name = 'string'\n_G[name] = {}\nstring.x = 1",
            "_G.table = {}\ntable.x = 1",
            "local env = _G\nfunction string.starts() end",
            // Statements that may never run are left to the runtime.
            "if not table.unpack then table.unpack = unpack end",
            "local function patch() string.trim = function() end end",
            // Members of other tables, and of tables inside a library.
            "local M = {}\nfunction M.starts() end\nM.string = 1\npackage.loaded.x = 1",
        ] {
            let result = convert_module("legacy.lua", source, Dialect::Lua51).unwrap();
            assert_eq!(result.luau, source);
        }
    }

    // The plain expressions a guarded fill-in may fall back to.
    const PLAIN: [&str; 16] = [
        "unpack",
        "compat.unpack",
        "a.b.c",
        "1",
        "0x10",
        "\"text\"",
        "'text'",
        "true",
        "false",
        "nil",
        "require(\"compat\")",
        "require \"compat\"",
        "make()",
        "make(a, b.c, 1, \"s\", nil)",
        "a.b.make(other(1), 'x')",
        "pick(first(second(third)))",
    ];

    #[test]
    fn guards_each_allowed_form_of_a_fill_in() {
        for (source, luau) in [
            (
                "os.time = os.time",
                "if not os.time then os.time = os.time end ",
            ),
            (
                "table.unpack = table.unpack or unpack",
                "if not table.unpack then table.unpack = table.unpack or unpack end ",
            ),
            (
                "table.unpack = (table.unpack or unpack)",
                "if not table.unpack then table.unpack = (table.unpack or unpack) end ",
            ),
            (
                "table.unpack=table.unpack or compat.unpack",
                "if not table.unpack then table.unpack=table.unpack or compat.unpack end ",
            ),
            // What surrounds the statement stays where it is on the line.
            (
                "table.unpack = table.unpack or unpack; -- 5.1",
                "if not table.unpack then table.unpack = table.unpack or unpack end ; -- 5.1",
            ),
            (
                "local f = print\ntable.unpack = table.unpack or unpack\n;(f)('side')",
                "local f = print\nif not table.unpack then table.unpack = table.unpack or unpack end \n;(f)('side')",
            ),
            (
                "#!/usr/bin/lua\n-- fino: lua51\r\nos.time = os.time\r\nos.clock = os.clock",
                "              \n-- fino: aot  \r\nif not os.time then os.time = os.time end \r\n\
                 if not os.clock then os.clock = os.clock end ",
            ),
            (
                "os.time=os.time os.clock=os.clock",
                "if not os.time then os.time=os.time end  if not os.clock then os.clock=os.clock end ",
            ),
            // A fill-in in a block or a function body runs when that does.
            (
                "do table.sort = table.sort end",
                "do if not table.sort then table.sort = table.sort end  end",
            ),
            (
                "local function patch()\n  os.time = os.time or 1\nend",
                "local function patch()\n  if not os.time then os.time = os.time or 1 end \nend",
            ),
            (
                "for index = 1, 2 do if index then os.time = os.time or index end end",
                "for index = 1, 2 do if index then if not os.time then os.time = os.time or index end  end end",
            ),
        ] {
            let result = convert_module("legacy.lua", source, Dialect::Lua51).unwrap();
            assert_eq!(result.luau, luau, "{source}");
        }
    }

    #[test]
    fn every_guarded_fill_in_parses_maps_back_and_converts_to_itself() {
        let members = [
            "table.unpack",
            "os.time",
            "math.pow",
            "string.len",
            "utf8.char",
        ];
        let contexts = [
            "{}",
            "{};",
            "local before = 1 {} local after = 2",
            "do {} end",
            "local function patch(first)\n\t{}\nend\nreturn patch",
            "if ready then {} else {} end",
            "repeat {} until done",
            "local value = function() {} end",
        ];
        let mut checked = 0;
        for member in members {
            let values = std::iter::once(member.to_owned())
                .chain(PLAIN.iter().map(|plain| format!("{member} or {plain}")))
                .chain(PLAIN.iter().map(|plain| format!("({member} or {plain})")));
            for value in values {
                let statement = format!("{member} = {value}");
                let guarded = format!("if not {member} then {statement} end ");
                for context in contexts {
                    let source = context.replace("{}", &statement);
                    let result = convert_module("legacy.lua", &source, Dialect::Lua51).unwrap();
                    assert_eq!(result.luau, context.replace("{}", &guarded), "{source}");
                    parse(&result.luau, LuaVersion::luau(), "guarded").unwrap();
                    // Offsets on either side of a guard are those of the source.
                    let added: usize = result.insertions.iter().map(|(_, length)| length).sum();
                    assert_eq!(result.luau.len(), source.len() + added);
                    let first = result.luau.find(&statement).unwrap();
                    assert_eq!(
                        result.source_offset(first),
                        source.find(&statement).unwrap()
                    );
                    assert_eq!(
                        result.source_offset(first - 1),
                        source.find(&statement).unwrap()
                    );
                    assert_eq!(result.source_offset(result.luau.len()), source.len());
                    // Converting the result again changes nothing.
                    let again = convert_module("legacy.lua", &result.luau, Dialect::Lua51).unwrap();
                    assert_eq!(again.luau, result.luau, "{source}");
                    assert!(again.insertions.is_empty(), "{source}");
                    checked += 1;
                }
            }
        }
        assert_eq!(
            checked,
            members.len() * (1 + 2 * PLAIN.len()) * contexts.len()
        );
    }

    #[test]
    fn leaves_every_other_fill_in_exactly_as_it_is() {
        let other_values = [
            // An index in brackets, anywhere.
            "compat[\"unpack\"]",
            "t[1]",
            "t.x.y[1]",
            "make(1)[2]",
            "make(t[1])",
            // More than one fallback, or an operator.
            "unpack or error()",
            "a or t[1]",
            "a and b",
            "-1",
            "not a",
            "#t",
            "a + b",
            "\"a\" .. b",
            "a == b",
            // Anything that is not a name, a literal or a plain call.
            "function(t) return t end",
            "{}",
            "{unpack}",
            "setmetatable({}, {})",
            "make{}",
            "...",
            "obj:get(1)",
            "obj.child:get()",
            "(unpack)",
            "make(1)(2)",
            "make(1).x",
            "require(\"compat\").unpack",
            "make((a))",
            "make(function() end)",
            // A value on more than one line.
            "make(\n  1\n)",
            "\n    unpack",
            "[[long\nstring]]",
        ];
        let mut sources: Vec<String> = other_values
            .iter()
            .map(|value| format!("table.unpack = table.unpack or {value}"))
            .collect();
        sources.extend(
            [
                "table.unpack = table.unpack\n    or unpack",
                "table.unpack = table.unpack or\r\n    unpack",
                "table\n.unpack = table.unpack",
                "table.unpack = (table.unpack)",
                "table.unpack = ((table.unpack or unpack))",
                "table.unpack = (table.unpack or unpack) or pick",
                // A target or a first operand in brackets.
                "math[\"pow\"] = math[\"pow\"]",
                "math[\"pow\"] = math[\"pow\"] or function(a, b) return a ^ b end;",
                "table['insert'] = table['insert'] or insert",
                "math.pow = math[\"pow\"] or pow",
                "math[\"pow\"] = math.pow or pow",
                // A name that is a local, a parameter or a loop variable
                // may be a table with a metatable, which a guard would change.
                "local table = table\ntable.unpack = table.unpack or unpack",
                "local function cache(vector) vector.magnitude = vector.magnitude or 1 end",
                "local string = setmetatable({}, {})\nstring.len = string.len or 0",
                "local os = {}\nlocal function later() os.time = os.time or 1 end",
                "for _, math in pairs(all) do math.abs = math.abs or 1 end",
                "for os = 1, 2 do local function f() os.time = os.time end end",
                "local function outer(table) return function() table.sort = table.sort end end",
                // A name the module has assigned, or may have through its environment.
                "table = {}\ntable.unpack = table.unpack or unpack",
                "function os() end\nos.time = os.time",
                "local env = getfenv()\nos.time = os.time",
                "rawset(_G, 'table', {})\ntable.unpack = table.unpack or unpack",
                // One that is already guarded.
                "if not table.unpack then table.unpack = table.unpack or unpack end",
                "if not os.time then os.time = os.time end ",
            ]
            .map(str::to_owned),
        );
        for source in sources {
            let result = convert_module("legacy.lua", &source, Dialect::Lua51).unwrap();
            assert_eq!(result.luau, source);
            assert!(result.insertions.is_empty(), "{source}");
        }
    }

    #[test]
    fn a_fill_in_of_a_member_luau_lacks_is_an_addition() {
        // A member Luau lacks is an addition.
        let error = convert_module(
            "legacy.lua",
            "table.pack2 = table.pack2 or table.pack",
            Dialect::Lua51,
        )
        .unwrap_err();
        assert!(error.message.starts_with("adding table.pack2"), "{error}");
    }

    #[test]
    fn a_library_name_bound_elsewhere_still_means_the_library() {
        for (source, message) in [
            // Assigning a parameter, a nested local or a loop variable of a
            // library's name leaves the library alone. So does `X = X or …`.
            (
                "local function f() local string = {}; string = nil end\nstring.x = 1",
                "adding string.x",
            ),
            (
                "local function merge(table, other) table = table or {} return table end\n\
                 table.x = 1",
                "adding table.x",
            ),
            (
                "do local os = 1; os = 2 end for math = 1, 2 do math = 3 end\nos.x = 1",
                "adding os.x",
            ),
            (
                "utf8 = utf8 or require('compat')\nutf8.x = 1",
                "adding utf8.x",
            ),
            // Reading or writing another global through `_G` rebinds nothing.
            (
                "_G.answer = 42\nprint(_G.answer, _G['x'])\nos.x = 1",
                "adding os.x",
            ),
        ] {
            let error = convert_module("legacy.lua", source, Dialect::Lua51).unwrap_err();
            assert!(error.message.starts_with(message), "{source}: {error}");
        }
    }
}
