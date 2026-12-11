//! Experimental source conversion from a Lua subset to Luau. This crate
//! parses and emits source without a Lua or Luau virtual machine.

use std::{fmt, ops::Range, str::FromStr};

use full_moon::{
    LuaVersion,
    ast::LocalAssignment,
    tokenizer::{Token, TokenReference, TokenType},
    visitors::Visitor,
};
use serde::Serialize;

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
}

/// Current lowerings preserve byte offsets and line numbers.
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

/// Convert one source module using the selected input grammar and Luau
/// runtime semantics. Import names remain relative to the supplied host.
pub fn convert_module(
    path: &str,
    source: &str,
    dialect: Dialect,
) -> Result<ConvertedModule, Diagnostic> {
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
    if let Some(diagnostic) = lowering.diagnostic {
        return Err(diagnostic);
    }
    let mut luau = source.to_owned();
    for (span, replacement) in lowering.edits {
        luau.replace_range(span, replacement);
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
    edits: Vec<(Range<usize>, &'static str)>,
    diagnostic: Option<Diagnostic>,
}

fn token_span(token: &Token) -> Range<usize> {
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
        self.edits.push((span, replacement));
    }
}

impl Visitor for Lowering {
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
    fn reports_detectable_unsupported_features_at_the_original_token() {
        for (source, token) in [
            ("local _ENV = {}; return value", "_ENV"),
            ("local resource <close> = nil", "close"),
            ("return 9007199254740993", "9007199254740993"),
            ("return 0x20000000000001", "0x20000000000001"),
            ("return {__pairs = pairs}", "__pairs"),
        ] {
            let error = convert_module("legacy.lua", source, Dialect::Lua54).unwrap_err();
            assert_eq!(&source[error.span], token);
        }
        assert!(convert_module("legacy.lua", "return 0x1e4", Dialect::Lua54).is_ok());
        assert!(convert_module("legacy.lua", "local _ENV = nil; return 1", Dialect::Lua51).is_ok());
    }
}
