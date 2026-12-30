//! Lua modules often add to the builtin library tables or fill them in for an
//! older Lua. Fino's library tables are read-only, so the first kind of
//! statement fails when the module loads. Report those at conversion time, and
//! replace the fill-ins that Luau already satisfies with a statement that
//! does nothing.

use std::ops::Range;

use full_moon::{
    ast::{
        Assignment, Ast, BinOp, Expression, FunctionDeclaration, FunctionName, Index,
        LocalAssignment, Prefix, Stmt, Suffix, Var,
    },
    node::Node,
    tokenizer::{Token, TokenReference, TokenType},
    visitors::Visitor,
};

use crate::{Diagnostic, token_span};

/// Luau's builtin library tables and the members each one has.
pub const BUILTIN_LIBRARIES: [(&str, &[&str]); 10] = [
    (
        "bit32",
        &[
            "arshift", "band", "bnot", "bor", "btest", "bxor", "byteswap", "countlz", "countrz",
            "extract", "lrotate", "lshift", "replace", "rrotate", "rshift",
        ],
    ),
    (
        "buffer",
        &[
            "copy",
            "create",
            "fill",
            "fromstring",
            "len",
            "readbits",
            "readf32",
            "readf64",
            "readi16",
            "readi32",
            "readi8",
            "readstring",
            "readu16",
            "readu32",
            "readu8",
            "tostring",
            "writebits",
            "writef32",
            "writef64",
            "writei16",
            "writei32",
            "writei8",
            "writestring",
            "writeu16",
            "writeu32",
            "writeu8",
        ],
    ),
    (
        "coroutine",
        &[
            "close",
            "create",
            "isyieldable",
            "resume",
            "running",
            "status",
            "wrap",
            "yield",
        ],
    ),
    ("debug", &["info", "traceback"]),
    (
        "math",
        &[
            "abs",
            "acos",
            "asin",
            "atan",
            "atan2",
            "ceil",
            "clamp",
            "cos",
            "cosh",
            "deg",
            "e",
            "exp",
            "floor",
            "fmod",
            "frexp",
            "huge",
            "isfinite",
            "isinf",
            "isnan",
            "ldexp",
            "lerp",
            "log",
            "log10",
            "map",
            "max",
            "min",
            "modf",
            "nan",
            "noise",
            "phi",
            "pi",
            "pow",
            "rad",
            "random",
            "randomseed",
            "round",
            "sign",
            "sin",
            "sinh",
            "sqrt",
            "sqrt2",
            "tan",
            "tanh",
            "tau",
        ],
    ),
    ("os", &["clock", "date", "difftime", "time"]),
    (
        "string",
        &[
            "byte", "char", "find", "format", "gmatch", "gsub", "len", "lower", "match", "pack",
            "packsize", "rep", "reverse", "split", "sub", "unpack", "upper",
        ],
    ),
    (
        "table",
        &[
            "clear", "clone", "concat", "create", "find", "foreach", "foreachi", "freeze", "getn",
            "insert", "isfrozen", "maxn", "move", "pack", "remove", "sort", "unpack",
        ],
    ),
    (
        "utf8",
        &["char", "charpattern", "codepoint", "codes", "len", "offset"],
    ),
    (
        "vector",
        &[
            "abs",
            "angle",
            "ceil",
            "clamp",
            "create",
            "cross",
            "dot",
            "floor",
            "lerp",
            "magnitude",
            "max",
            "min",
            "normalize",
            "one",
            "sign",
            "zero",
        ],
    ),
];

fn members(library: &str) -> Option<&'static [&'static str]> {
    BUILTIN_LIBRARIES
        .iter()
        .find(|(name, _)| *name == library)
        .map(|&(_, members)| members)
}

fn identifier(token: &TokenReference) -> Option<&str> {
    match token.token_type() {
        TokenType::Identifier { identifier } => Some(identifier.as_str()),
        _ => None,
    }
}

/// The library, member and library token of `library.member` or `library["member"]`.
fn member(var: &Var) -> Option<(&str, &str, &Token)> {
    let Var::Expression(var) = var else {
        return None;
    };
    let Prefix::Name(library) = var.prefix() else {
        return None;
    };
    let mut suffixes = var.suffixes();
    let (Some(Suffix::Index(index)), None) = (suffixes.next(), suffixes.next()) else {
        return None;
    };
    let name = match index {
        Index::Dot { name, .. } => identifier(name)?,
        Index::Brackets { expression, .. } => match &**expression {
            Expression::String(key) => match key.token_type() {
                TokenType::StringLiteral { literal, .. } => literal.as_str(),
                _ => return None,
            },
            _ => return None,
        },
        _ => return None,
    };
    Some((identifier(library)?, name, library.token()))
}

// The operand that decides `a or b or c` when it is true, through parentheses.
fn first_operand(expression: &Expression) -> &Expression {
    match expression {
        Expression::Parentheses { expression, .. } => first_operand(expression),
        Expression::BinaryOperator {
            lhs,
            binop: BinOp::Or(_),
            ..
        } => first_operand(lhs),
        other => other,
    }
}

/// `library.member = library.member or fallback` for a member Luau has. The
/// member is never false, so the fallbacks are never evaluated and the
/// statement assigns the member to itself.
fn fills_in_existing_member(assignment: &Assignment) -> Option<&str> {
    let mut variables = assignment.variables().iter();
    let mut expressions = assignment.expressions().iter();
    let (Some(target), None) = (variables.next(), variables.next()) else {
        return None;
    };
    let (Some(value), None) = (expressions.next(), expressions.next()) else {
        return None;
    };
    let Expression::Var(current) = first_operand(value) else {
        return None;
    };
    let (library, name, _) = member(target)?;
    let (current_library, current_name, _) = member(current)?;
    (library == current_library && name == current_name && members(library)?.contains(&name))
        .then_some(library)
}

// `string = string` and `local string = string` keep naming the builtin table.
fn renames(value: Option<&Expression>, name: &str) -> bool {
    matches!(value, Some(Expression::Var(Var::Name(value))) if identifier(value) == Some(name))
}

fn shadows(assignment: &LocalAssignment, shadowed: &mut Vec<String>) {
    let mut expressions = assignment.expressions().iter();
    for name in assignment.names() {
        let value = expressions.next();
        if let Some(name) = identifier(name)
            && !renames(value, name)
        {
            shadowed.push(name.to_owned());
        }
    }
}

/// Where the module assigns a library's name a value of its own, at any
/// depth. A function that does so may have been called by the time a later
/// statement runs. An assignment to a nested local of that name is recorded
/// too, which only makes the check more cautious.
#[derive(Default)]
struct Rebound(Vec<(usize, String)>);

impl Rebound {
    fn record(&mut self, name: &TokenReference) {
        if let Some(library) = identifier(name)
            && members(library).is_some()
        {
            self.0
                .push((name.token().start_position().bytes(), library.to_owned()));
        }
    }
}

impl Visitor for Rebound {
    fn visit_assignment(&mut self, assignment: &Assignment) {
        let mut expressions = assignment.expressions().iter();
        for variable in assignment.variables() {
            let value = expressions.next();
            if let Var::Name(name) = variable
                && !identifier(name).is_some_and(|text| renames(value, text))
            {
                self.record(name);
            }
        }
    }

    fn visit_function_declaration(&mut self, function: &FunctionDeclaration) {
        let name = function.name();
        if let (1, None) = (name.names().len(), name.method_name()) {
            self.record(name.names().iter().next().unwrap());
        }
    }
}

fn written(name: &FunctionName) -> Option<(&str, &str, &Token)> {
    let mut names = name.names().iter();
    let library = names.next()?;
    let member = match (names.next(), names.next(), name.method_name()) {
        (Some(member), None, None) => member,
        (None, None, Some(method)) => method,
        _ => return None,
    };
    Some((identifier(library)?, identifier(member)?, library.token()))
}

fn unsupported(library: &str, name: &str, token: &Token) -> Option<Diagnostic> {
    let message = if members(library)?.contains(&name) {
        format!(
            "assigning to the builtin {library}.{name} is unsupported; \
             Fino's builtins are read-only"
        )
    } else {
        format!(
            "adding {library}.{name} to a builtin library is unsupported; \
             Fino's builtins are read-only, so keep it in a local or module table"
        )
    };
    Some(Diagnostic {
        message,
        span: token_span(token),
    })
}

/// A statement that does nothing. Luau has no empty statement.
pub(crate) const NOTHING: &str = "do end";

/// Check the statements that run whenever the module loads. Returns the
/// statements to blank, each with the offset at which to write [`NOTHING`],
/// and the first assignment that cannot work. Statements inside functions and
/// branches may never run, so those are left to fail at runtime if they do.
pub(crate) fn check(ast: &Ast, source: &str) -> (Vec<(Range<usize>, usize)>, Option<Diagnostic>) {
    let mut rebound = Rebound::default();
    rebound.visit_ast(ast);
    let mut shadowed = Vec::new();
    let mut dropped = Vec::new();
    let mut diagnostic = None;
    for statement in ast.nodes().stmts() {
        let start = statement.start_position().map_or(0, |start| start.bytes());
        let builtin = |library: &str| {
            members(library).is_some()
                && !shadowed.iter().any(|name| name == library)
                && !rebound
                    .0
                    .iter()
                    .any(|(at, name)| *at < start && name == library)
        };
        let found = match statement {
            Stmt::LocalAssignment(assignment) => {
                shadows(assignment, &mut shadowed);
                continue;
            }
            Stmt::LocalFunction(function) => {
                shadowed.extend(identifier(function.name()).map(str::to_owned));
                continue;
            }
            Stmt::Assignment(assignment) => {
                if let Some(library) = fills_in_existing_member(assignment)
                    && builtin(library)
                    && let Some(end) = assignment.end_position()
                    // The replacement has to fit on one of the statement's lines.
                    && let Some(line) = source[start..end.bytes()]
                        .split_inclusive('\n')
                        .scan(start, |at, line| {
                            let from = *at;
                            *at += line.len();
                            Some((from, line.trim_end_matches(['\r', '\n'])))
                        })
                        .find(|(_, line)| line.len() >= NOTHING.len())
                {
                    // The statement's own semicolon stays and still ends it.
                    dropped.push((start..end.bytes(), line.0));
                    continue;
                }
                assignment
                    .variables()
                    .iter()
                    .filter_map(member)
                    .find(|(library, _, _)| builtin(library))
            }
            Stmt::FunctionDeclaration(function) => {
                written(function.name()).filter(|(library, _, _)| builtin(library))
            }
            _ => None,
        };
        if let Some((library, name, token)) = found
            && diagnostic.is_none()
        {
            diagnostic = unsupported(library, name, token);
        }
    }
    (dropped, diagnostic)
}
