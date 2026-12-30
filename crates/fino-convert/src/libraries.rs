//! Lua modules often add to the builtin library tables or fill them in for an
//! older Lua. Fino's library tables are read-only, so the first kind of
//! statement fails when the module loads. Report those at conversion time, and
//! guard the plainest fill-ins so that they assign only a member that is
//! missing. Every other write is left as it is and fails if it runs against a
//! read-only library.

use std::ops::Range;

use full_moon::{
    ast::{
        Assignment, Ast, BinOp, Block, Call, Expression, FunctionArgs, FunctionBody, FunctionCall,
        FunctionDeclaration, FunctionName, GenericFor, If, Index, LocalAssignment, LocalFunction,
        NumericFor, Parameter, Prefix, Stmt, Suffix, UnOp, Var, VarExpression,
    },
    node::Node,
    tokenizer::{Symbol, Token, TokenReference, TokenType},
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

/// The library and member tokens of `library.member`, in that form only.
fn dot_member(var: &Var) -> Option<(&TokenReference, &TokenReference)> {
    let Var::Expression(var) = var else {
        return None;
    };
    let Prefix::Name(library) = var.prefix() else {
        return None;
    };
    let mut suffixes = var.suffixes();
    let (Some(Suffix::Index(Index::Dot { name, .. })), None) = (suffixes.next(), suffixes.next())
    else {
        return None;
    };
    (identifier(library).is_some() && identifier(name).is_some()).then_some((library, name))
}

/// The last token of a name or dotted name, or of a call of one when `call`
/// is set. The call takes plain arguments in parentheses or one string.
fn path_end<'a>(
    prefix: &'a Prefix,
    suffixes: impl Iterator<Item = &'a Suffix>,
    call: bool,
) -> Option<&'a TokenReference> {
    let Prefix::Name(name) = prefix else {
        return None;
    };
    let mut last = name;
    let mut called = false;
    for suffix in suffixes {
        if called {
            return None;
        }
        match suffix {
            Suffix::Index(Index::Dot { name, .. }) => last = name,
            Suffix::Call(Call::AnonymousCall(arguments)) if call => {
                last = match &**arguments {
                    FunctionArgs::Parentheses {
                        parentheses,
                        arguments,
                    } if arguments.iter().all(|value| plain_end(value).is_some()) => {
                        parentheses.tokens().1
                    }
                    FunctionArgs::String(text) => text,
                    _ => return None,
                };
                called = true;
            }
            _ => return None,
        }
    }
    (called == call).then_some(last)
}

/// The last token of a plain expression: a name, a dotted name, a number, a
/// string, `true`, `false` or `nil`, or a call of a name or dotted name with
/// plain arguments. Anything else is not plain.
fn plain_end(expression: &Expression) -> Option<&TokenReference> {
    match expression {
        Expression::Number(token) | Expression::String(token) => Some(token),
        Expression::Symbol(token) => matches!(
            token.token_type(),
            TokenType::Symbol {
                symbol: Symbol::True | Symbol::False | Symbol::Nil
            }
        )
        .then_some(token),
        Expression::Var(Var::Name(name)) => Some(name),
        Expression::Var(Var::Expression(var)) => path_end(var.prefix(), var.suffixes(), false),
        Expression::FunctionCall(call) => path_end(call.prefix(), call.suffixes(), true),
        _ => None,
    }
}

/// The last token of a value that is `library.member`, `library.member or E`
/// or `(library.member or E)`, where `E` is plain.
fn fill_in_end<'a>(value: &'a Expression, library: &str, name: &str) -> Option<&'a TokenReference> {
    let member = |expression: &'a Expression| match expression {
        Expression::Var(var) => dot_member(var).filter(|(found, member)| {
            identifier(found) == Some(library) && identifier(member) == Some(name)
        }),
        _ => None,
    };
    let fallback = |expression: &'a Expression| match expression {
        Expression::BinaryOperator {
            lhs,
            binop: BinOp::Or(_),
            rhs,
        } if member(lhs).is_some() => plain_end(rhs),
        _ => None,
    };
    match value {
        Expression::Parentheses {
            contained,
            expression,
        } => fallback(expression).map(|_| contained.tokens().1),
        value => member(value)
            .map(|(_, member)| member)
            .or_else(|| fallback(value)),
    }
}

/// `library.member = library.member or fallback` in any form, for a member
/// Luau has, as the library and the member. While the member is there, the
/// fallbacks are never evaluated and the statement assigns the member to
/// itself. A statement of this kind is never reported.
fn fills_in_existing_member(assignment: &Assignment) -> Option<(&str, &str)> {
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
        .then_some((library, name))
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

/// Where a library's name may stop meaning the builtin table for the
/// statements that follow: a global assignment to that name at any depth, in
/// case its function has been called by then, or a use of the environment
/// itself, which can rebind any name.
#[derive(Default)]
struct Rebound {
    // The offset and the library, or `None` for every library.
    at: Vec<(usize, Option<String>)>,
    // Locals in scope during the visit. The first list is the module's own.
    scopes: Vec<Vec<String>>,
    // `_G` tokens that only reach a global that is not a library.
    plain_globals: Vec<usize>,
    // The fill-ins that may be guarded: extent, library and `library.member`.
    fill_ins: Vec<(Range<usize>, String, String)>,
    // The blocks that run only while a member is missing, as `if not
    // library.member then` leaves them, and the member each open block has.
    guarded: Vec<(*const Block, String)>,
    inside: Vec<Option<String>>,
}

impl Rebound {
    fn find(ast: &Ast) -> Self {
        let mut rebound = Self::default();
        rebound.visit_ast(ast);
        let plain = std::mem::take(&mut rebound.plain_globals);
        rebound
            .at
            .retain(|(at, library)| library.is_some() || !plain.contains(at));
        rebound
    }

    // Whether the library's name may mean something else by this offset.
    fn by(&self, start: usize, library: &str) -> bool {
        self.at
            .iter()
            .any(|(at, name)| *at < start && name.as_deref().is_none_or(|name| name == library))
    }

    /// A fill-in that a guard cannot change the meaning of. All of this holds:
    /// one target and one value, on one line. The target is `library.member`
    /// for a member Luau has, and the library's name is not a local, a
    /// parameter or a loop variable here. The value is the same
    /// `library.member`, alone or followed by `or` and a plain expression,
    /// and that much may be in parentheses.
    fn fill_in(&self, assignment: &Assignment) -> Option<(Range<usize>, String, String)> {
        let mut targets = assignment.variables().iter();
        let mut values = assignment.expressions().iter();
        let (Some(target), None, Some(value), None) =
            (targets.next(), targets.next(), values.next(), values.next())
        else {
            return None;
        };
        let (first, member) = dot_member(target)?;
        let (library, name) = (identifier(first)?, identifier(member)?);
        if !members(library)?.contains(&name)
            || self.scopes.iter().flatten().any(|local| local == library)
        {
            return None;
        }
        let guard = format!("{library}.{name}");
        // One that is already guarded stays as it is.
        if self.inside.iter().flatten().any(|member| *member == guard) {
            return None;
        }
        let last = fill_in_end(value, library, name)?;
        let (start, end) = (first.token().start_position(), last.token().end_position());
        (start.line() == end.line())
            .then(|| (start.bytes()..end.bytes(), library.to_owned(), guard))
    }

    fn declare<'a>(&mut self, names: impl IntoIterator<Item = &'a TokenReference>) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.extend(names.into_iter().filter_map(identifier).map(str::to_owned));
        }
    }

    fn open<'a>(&mut self, names: impl IntoIterator<Item = &'a TokenReference>) {
        self.scopes.push(Vec::new());
        self.declare(names);
    }

    // A local or parameter inside a function, loop or block. Assigning it
    // changes nothing for the module's own statements. A module-level local
    // that still names the library does: `local table = table; table = {}`.
    fn nested_local(&self, name: &str) -> bool {
        self.scopes
            .iter()
            .skip(1)
            .any(|scope| scope.iter().any(|local| local == name))
    }

    fn assigned(&mut self, name: &TokenReference) {
        if let Some(library) = identifier(name)
            && members(library).is_some()
            && !self.nested_local(library)
        {
            let at = name.token().start_position().bytes();
            self.at.push((at, Some(library.to_owned())));
        }
    }

    // `_G.name` and `_G["name"]` for a name that is not a library.
    fn plain_global(&mut self, prefix: &Prefix, index: Option<&Suffix>) {
        let Prefix::Name(global) = prefix else {
            return;
        };
        let name = match index {
            Some(Suffix::Index(Index::Dot { name, .. })) => identifier(name),
            Some(Suffix::Index(Index::Brackets { expression, .. })) => match &**expression {
                Expression::String(key) => match key.token_type() {
                    TokenType::StringLiteral { literal, .. } => Some(literal.as_str()),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        if identifier(global) == Some("_G") && name.is_some_and(|name| members(name).is_none()) {
            self.plain_globals
                .push(global.token().start_position().bytes());
        }
    }
}

impl Visitor for Rebound {
    fn visit_if(&mut self, branch: &If) {
        if let Expression::UnaryOperator {
            unop: UnOp::Not(_),
            expression,
        } = branch.condition()
            && let Expression::Var(var) = &**expression
            && let Some((library, name)) = dot_member(var)
            && let (Some(library), Some(name)) = (identifier(library), identifier(name))
        {
            self.guarded
                .push((branch.block(), format!("{library}.{name}")));
        }
    }

    fn visit_block(&mut self, block: &Block) {
        self.open([]);
        let member = self
            .guarded
            .iter()
            .find(|(guarded, _)| std::ptr::eq(*guarded, block))
            .map(|(_, member)| member.clone());
        self.inside.push(member);
    }

    fn visit_block_end(&mut self, _: &Block) {
        self.scopes.pop();
        self.inside.pop();
    }

    fn visit_function_body(&mut self, body: &FunctionBody) {
        self.open(
            body.parameters()
                .iter()
                .filter_map(|parameter| match parameter {
                    Parameter::Name(name) => Some(name),
                    _ => None,
                }),
        );
    }

    fn visit_function_body_end(&mut self, _: &FunctionBody) {
        self.scopes.pop();
    }

    fn visit_numeric_for(&mut self, numeric: &NumericFor) {
        self.open([numeric.index_variable()]);
    }

    fn visit_numeric_for_end(&mut self, _: &NumericFor) {
        self.scopes.pop();
    }

    fn visit_generic_for(&mut self, generic: &GenericFor) {
        self.open(generic.names());
    }

    fn visit_generic_for_end(&mut self, _: &GenericFor) {
        self.scopes.pop();
    }

    // A local is in scope after its statement, a local function inside itself.
    fn visit_local_assignment_end(&mut self, assignment: &LocalAssignment) {
        self.declare(assignment.names());
    }

    fn visit_local_function(&mut self, function: &LocalFunction) {
        self.declare([function.name()]);
    }

    fn visit_assignment(&mut self, assignment: &Assignment) {
        if let Some(fill_in) = self.fill_in(assignment) {
            self.fill_ins.push(fill_in);
        }
        let mut expressions = assignment.expressions().iter();
        for variable in assignment.variables() {
            let value = expressions.next();
            // `utf8 = utf8 or fallback` keeps the library, as `utf8 = utf8` does.
            if let Var::Name(name) = variable
                && !identifier(name).is_some_and(|text| renames(value.map(first_operand), text))
            {
                self.assigned(name);
            }
        }
    }

    fn visit_function_declaration(&mut self, function: &FunctionDeclaration) {
        let name = function.name();
        if let (1, None) = (name.names().len(), name.method_name()) {
            self.assigned(name.names().iter().next().unwrap());
        }
    }

    fn visit_var_expression(&mut self, var: &VarExpression) {
        self.plain_global(var.prefix(), var.suffixes().next());
    }

    fn visit_function_call(&mut self, call: &FunctionCall) {
        self.plain_global(call.prefix(), call.suffixes().next());
    }

    fn visit_identifier(&mut self, token: &Token) {
        if let TokenType::Identifier { identifier } = token.token_type()
            && matches!(identifier.as_str(), "_G" | "getfenv" | "setfenv")
        {
            self.at.push((token.start_position().bytes(), None));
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

/// Returns the fill-ins to guard, each as its extent and the member it fills
/// in, and the first assignment that cannot work.
///
/// A fill-in is guarded only in the one plain form that [`Rebound::fill_in`]
/// describes, and only while its library's name still means the global: the
/// module has not assigned the name or reached its environment before then.
/// A guard reads the member once more and leaves out an assignment of the
/// member to itself, which a table with a metatable could tell apart.
///
/// Other writes are checked in the statements that run whenever the module
/// loads. Those inside functions and branches may never run, so they are
/// left to fail at runtime if they do, and so is a fill-in in any other form.
pub(crate) fn check(ast: &Ast) -> (Vec<(Range<usize>, String)>, Option<Diagnostic>) {
    let rebound = Rebound::find(ast);
    let guarded = rebound
        .fill_ins
        .iter()
        .filter(|(extent, library, _)| !rebound.by(extent.start, library))
        .map(|(extent, _, member)| (extent.clone(), member.clone()))
        .collect();
    let mut shadowed = Vec::new();
    let mut diagnostic = None;
    for statement in ast.nodes().stmts() {
        let start = statement.start_position().map_or(0, |start| start.bytes());
        let builtin = |library: &str| {
            members(library).is_some()
                && !shadowed.iter().any(|name| name == library)
                && !rebound.by(start, library)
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
                if fills_in_existing_member(assignment).is_some() {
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
    (guarded, diagnostic)
}
