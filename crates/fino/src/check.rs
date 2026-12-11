use std::{
    collections::{HashMap, HashSet},
    fmt,
    io::{self, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use full_moon::{
    ast::LuaVersion,
    tokenizer::{Lexer, LexerResult, TokenType},
};
use serde::Serialize;

use crate::modules::{self, ModuleId, ModuleSource, SourceFiles, imports::import_sites};

mod native;

/// A check result before rendering it to text or JSON.
#[derive(Debug, Serialize)]
pub struct CheckReport {
    pub ok: bool,
    pub diagnostics: Vec<CheckDiagnostic>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize)]
pub struct CheckDiagnostic {
    pub severity: CheckSeverity,
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<CheckRange>,
    #[serde(skip)]
    display: String,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckSeverity {
    Error,
    Warning,
}

/// One-based authored line and column, counting Unicode scalar values.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
pub struct CheckPosition {
    pub line: usize,
    pub column: usize,
}

/// Half-open range in the authored source.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize)]
pub struct CheckRange {
    pub start: CheckPosition,
    pub end: CheckPosition,
}

impl CheckReport {
    fn failed(diagnostic: CheckDiagnostic) -> Self {
        Self {
            ok: false,
            diagnostics: vec![diagnostic],
        }
    }

    fn emit_text(self) -> Result<(), String> {
        if !self.ok {
            return Err(self.to_string());
        }
        let mut stderr = io::stderr().lock();
        for diagnostic in self.diagnostics {
            writeln!(stderr, "{}", diagnostic.display)
                .map_err(|error| format!("stderr: {error}"))?;
        }
        Ok(())
    }
}

impl fmt::Display for CheckReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, diagnostic) in self.diagnostics.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            f.write_str(&diagnostic.display)?;
        }
        Ok(())
    }
}

enum Underline {
    Span,
    Point,
}

impl CheckDiagnostic {
    fn error(code: &str, message: String, path: Option<&Path>) -> Self {
        Self {
            severity: CheckSeverity::Error,
            code: code.to_owned(),
            display: message.clone(),
            message,
            path: path.map(|path| path.display().to_string()),
            range: None,
        }
    }

    fn with_span(
        mut self,
        path: &Path,
        source: &str,
        span: Range<usize>,
        underline: Underline,
    ) -> Self {
        self.path = Some(path.display().to_string());
        let position = |offset| {
            modules::source_position(source, offset)
                .map(|(line, column)| CheckPosition { line, column })
        };
        self.range = position(span.start)
            .zip(position(span.end))
            .map(|(start, end)| CheckRange { start, end });
        let preview = match underline {
            Underline::Span => span,
            Underline::Point => {
                let width = source
                    .get(span.start..)
                    .and_then(|s| s.chars().next())
                    .map_or(0, char::len_utf8);
                span.start..span.start + width
            }
        };
        let (first, rest) = self.display.split_once('\n').unwrap_or((&self.display, ""));
        self.display = modules::source_diagnostic(path, source, preview, first)
            .map(|mut display| {
                if !rest.is_empty() {
                    display.push('\n');
                    display.push_str(rest);
                }
                display
            })
            .unwrap_or_else(|| format!("{}: {}", path.display(), self.display));
        self
    }
}

// Stage just the reachable modules using numeric file names. Only require
// literals change; keep a second set of spans for diagnostics after each edit.
struct Analyzer {
    sources: SourceFiles,
    ids: HashMap<ModuleId, usize>,
    active: Vec<ModuleId>,
    deferred: Vec<ModuleId>,
    files: HashMap<usize, SourceMap>,
}

struct SourceMap {
    path: PathBuf,
    source: Arc<ModuleSource>,
    staged: String,
    edits: Vec<(Range<usize>, Range<usize>)>,
}

fn has_check_mode(source: &str) -> bool {
    let lexer = Lexer::new(source, LuaVersion::luau());
    let Some(LexerResult::Ok(first) | LexerResult::Recovered(first, _)) = lexer.current() else {
        return false;
    };
    first.leading_trivia().any(|token| {
        matches!(
            token.token_type(),
            TokenType::SingleLineComment { comment }
                if matches!(comment.trim_end(), "!strict" | "!nonstrict" | "!nocheck")
        )
    })
}

impl Analyzer {
    fn reserve(&mut self, module_id: &ModuleId) -> usize {
        let next = self.ids.len();
        *self.ids.entry(module_id.clone()).or_insert(next)
    }

    fn module(&mut self, module_id: &ModuleId, path: &Path) -> Result<usize, Box<CheckDiagnostic>> {
        if let Some(message) = modules::cycle(&self.active, module_id) {
            return Err(CheckDiagnostic::error("ImportCycle", message, Some(path)).into());
        }
        let id = self.reserve(module_id);
        if self.files.contains_key(&id) {
            return Ok(id);
        }
        self.active.push(module_id.clone());
        let module = self
            .sources
            .read(module_id)
            .map_err(|message| CheckDiagnostic::error("SourceError", message, Some(path)))?;
        if id != 0 && module.is_script() {
            return Err(CheckDiagnostic::error(
                "ImportError",
                modules::script_import_error(path),
                Some(path),
            )
            .into());
        }
        let text = module.luau();
        let mut staged = String::new();
        let mut edits = Vec::new();
        let mut copied = 0;
        let untyped = self.sources.is_untyped_lua(module_id) && !has_check_mode(text);
        if untyped {
            staged.push_str("--!nocheck\n--!nolint\n");
            edits.push((0..staged.len(), 0..0));
        }
        let diagnostic = |code, span, message| {
            CheckDiagnostic::error(code, message, None).with_span(path, text, span, Underline::Span)
        };
        let imports = import_sites(text, &self.sources).map_err(|error| {
            let (start, end) = error.range();
            diagnostic(
                "SyntaxError",
                start.bytes()..end.bytes(),
                format!("cannot parse module: {}", error.error_message()),
            )
        })?;
        for site in imports {
            let literal = site.literal;
            let child = self
                .sources
                .resolve(module_id, &site.spec)
                .map_err(|message| diagnostic("ImportError", literal.clone(), message))?;
            let child_id = if untyped && site.deferred {
                // Visit this module's eager imports after unwinding the current chain.
                // Lazy legacy requires may point back at a module that initializes first.
                let id = self.reserve(&child);
                self.deferred.push(child);
                id
            } else {
                self.module(&child, child.as_ref())?
            };
            staged.push_str(&text[copied..literal.start]);
            let start = staged.len();
            staged.push_str(&format!("\"./{child_id}\""));
            copied = literal.end;
            edits.push((start..staged.len(), literal));
        }
        staged.push_str(&text[copied..]);
        self.files.insert(
            id,
            SourceMap {
                path: path.to_owned(),
                source: module,
                staged,
                edits,
            },
        );
        self.active.pop();
        Ok(id)
    }

    fn diagnostic(&self, native: native::Diagnostic) -> CheckDiagnostic {
        let mut diagnostic = CheckDiagnostic {
            severity: if native.warning {
                CheckSeverity::Warning
            } else {
                CheckSeverity::Error
            },
            display: if native.module_name.is_empty() {
                native.message.clone()
            } else {
                format!("{}: {}", native.code, native.message)
            },
            code: native.code,
            message: native.message,
            path: None,
            range: None,
        };
        let file = native
            .module_name
            .strip_suffix(".luau")
            .and_then(|name| name.parse::<usize>().ok())
            .and_then(|id| self.files.get(&id));
        if let Some(file) = file {
            diagnostic.path = Some(file.path.display().to_string());
            if let Some(start) = file.remap(native.start, false) {
                let end = if native.start == native.end {
                    start
                } else {
                    file.remap(native.end, true).unwrap_or(start).max(start)
                };
                return diagnostic.with_span(
                    &file.path,
                    &file.source.original,
                    start..end,
                    Underline::Point,
                );
            }
        }
        if !native.module_name.is_empty() {
            let (line, column) = native.start;
            diagnostic.display = format!(
                "{}({},{}): {}",
                native.module_name,
                line + 1,
                column + 1,
                diagnostic.display
            );
        }
        diagnostic
    }
}

impl SourceMap {
    fn remap(&self, (line, column): (usize, usize), end: bool) -> Option<usize> {
        let line_start = if line == 0 {
            0
        } else {
            self.staged.match_indices('\n').nth(line - 1)?.0 + 1
        };
        let line_text = self.staged.get(line_start..)?.split('\n').next()?;
        if column > line_text.len() {
            return None;
        }
        let offset = line_start.checked_add(column)?;
        let emitted = match self
            .edits
            .iter()
            .rev()
            .find(|(staged, _)| staged.start <= offset)
        {
            None => offset,
            Some((staged, original)) if offset >= staged.end => {
                original.end + (offset - staged.end)
            }
            Some((staged, original)) if end && offset > staged.start => original.end,
            Some((_, original)) => original.start,
        };
        self.source
            .original
            .is_char_boundary(emitted)
            .then_some(emitted)
    }
}

pub(crate) fn check_file(path: &Path, namespaces: crate::Namespaces) -> Result<(), String> {
    file_report(path, namespaces).emit_text()
}

/// Check a saved file and return diagnostics without writing to stderr.
pub fn file_report(path: &Path, namespaces: crate::Namespaces) -> CheckReport {
    let id = match ModuleId::file(path) {
        Ok(id) => id,
        Err(message) => {
            return CheckReport::failed(CheckDiagnostic::error("SourceError", message, Some(path)));
        }
    };
    let sources = match SourceFiles::recording().with_entry(id.as_ref()) {
        Ok(sources) => sources.with_namespaces(namespaces),
        Err(message) => {
            return CheckReport::failed(CheckDiagnostic::error("ImportError", message, Some(path)));
        }
    };
    check_graph(&id, path, sources)
}

pub(crate) fn check_inline(
    language: crate::InlineLanguage,
    text: &str,
    namespaces: crate::Namespaces,
) -> Result<(), String> {
    inline_report(language, text, namespaces).emit_text()
}

/// Check inline source and its reachable import graph without writing to stderr.
pub fn inline_report(
    language: crate::InlineLanguage,
    text: &str,
    namespaces: crate::Namespaces,
) -> CheckReport {
    let id = ModuleId::Inline(language);
    let sources = match SourceFiles::for_inline(language, text) {
        Ok(sources) => sources.with_namespaces(namespaces),
        Err(message) => {
            return CheckReport::failed(CheckDiagnostic::error(
                "SourceError",
                message,
                Some(id.as_ref()),
            ));
        }
    };
    check_graph(&id, id.as_ref(), sources)
}

fn check_graph(id: &ModuleId, path: &Path, sources: SourceFiles) -> CheckReport {
    let mut analyzer = Analyzer {
        sources,
        ids: HashMap::new(),
        active: Vec::new(),
        deferred: Vec::new(),
        files: HashMap::new(),
    };
    let root = match analyzer.module(id, path) {
        Ok(root) => root,
        Err(diagnostic) => return CheckReport::failed(*diagnostic),
    };
    while let Some(child) = analyzer.deferred.pop() {
        if let Err(diagnostic) = analyzer.module(&child, child.as_ref()) {
            return CheckReport::failed(*diagnostic);
        }
    }
    let sources: Vec<_> = (0..analyzer.files.len())
        .map(|id| analyzer.files[&id].staged.as_str())
        .collect();
    let (ok, native) = native::analyze(&sources, &[root]);
    let mut seen = HashSet::new();
    let diagnostics: Vec<_> = native
        .into_iter()
        .map(|diagnostic| analyzer.diagnostic(diagnostic))
        .filter(|diagnostic| seen.insert(diagnostic.clone()))
        .collect();
    if !ok && diagnostics.is_empty() {
        return CheckReport::failed(CheckDiagnostic::error(
            "AnalyzerError",
            "Luau analysis failed without diagnostics".to_owned(),
            None,
        ));
    }
    CheckReport { ok, diagnostics }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::check_file;

    #[test]
    fn malformed_handwritten_import_reports_its_own_file_and_token() {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("entry.luau");
        fs::write(&entry, "return require(\"./helper\")").unwrap();
        fs::write(
            dir.path().join("helper.luau"),
            "--!strict\nlocal a = require(\n",
        )
        .unwrap();
        let message = check_file(&entry).unwrap_err();
        assert!(
            message.contains("helper.luau:2:18: cannot parse module:"),
            "{message}"
        );
        assert!(
            message.contains("local a = require(\n                 ^"),
            "{message}"
        );
    }

    #[test]
    fn missing_and_ambiguous_imports_underline_original_literals() {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("entry.luau");
        fs::write(&entry, "--!strict\nreturn require(\"./missing\")").unwrap();
        let msg = check_file(&entry).unwrap_err();
        assert!(
            msg.contains("entry.luau:2:16: module \"./missing\" not found"),
            "{msg}"
        );
        assert!(msg.ends_with("               ^^^^^^^^^^^"), "{msg}");

        fs::write(dir.path().join("same.lua"), "return 1").unwrap();
        fs::write(dir.path().join("same.luau"), "return 2").unwrap();
        fs::write(
            dir.path().join("child.luau"),
            "\nreturn require(\"./same\")",
        )
        .unwrap();
        fs::write(&entry, "return require(\"./child\")").unwrap();
        let msg = check_file(&entry).unwrap_err();
        assert!(
            msg.contains("child.luau:2:16: ambiguous module \"./same\""),
            "{msg}"
        );
        assert!(msg.ends_with("               ^^^^^^^^"), "{msg}");
    }
}
