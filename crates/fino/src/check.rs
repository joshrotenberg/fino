use std::{
    collections::{HashMap, HashSet},
    fmt,
    io::{self, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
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
    files: HashMap<usize, SourceMap>,
}

struct SourceMap {
    path: PathBuf,
    source: Arc<ModuleSource>,
    staged: String,
    edits: Vec<(Range<usize>, Range<usize>)>,
}

impl Analyzer {
    fn module(&mut self, module_id: &ModuleId, path: &Path) -> Result<usize, Box<CheckDiagnostic>> {
        if let Some(start) = self
            .active
            .iter()
            .position(|ancestor| ancestor == module_id)
            && !self.active[start..]
                .iter()
                .all(|id| self.legacy_nocheck(id))
        {
            let message = modules::cycle(&self.active, module_id).expect("active cycle");
            return Err(CheckDiagnostic::error("ImportCycle", message, Some(path)).into());
        }
        if let Some(id) = self.ids.get(module_id) {
            return Ok(*id);
        }
        let id = self.ids.len();
        self.ids.insert(module_id.clone(), id);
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
        let diagnostic = |code, span, message| {
            CheckDiagnostic::error(code, message, None).with_span(
                path,
                &module.original,
                span,
                Underline::Span,
            )
        };
        let imports = import_sites(text).map_err(|error| {
            let (start, end) = error.range();
            diagnostic(
                "SyntaxError",
                start.bytes()..end.bytes(),
                format!("cannot parse module: {}", error.error_message()),
            )
        })?;
        for (literal, spec) in imports {
            let child = self
                .sources
                .resolve(module_id, &spec)
                .map_err(|message| diagnostic("ImportError", literal.clone(), message))?;
            let child_id = self.module(&child, child.as_ref())?;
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

    // Legacy packages use deferred requires that create cycles in the static
    // graph. Luau accepts them in nocheck mode. The runtime still detects
    // cycles encountered while executing module initializers.
    fn legacy_nocheck(&self, id: &ModuleId) -> bool {
        id.as_ref().extension().is_some_and(|ext| ext == "lua")
            && self.sources.read(id).is_ok_and(|source| {
                source.luau().trim_start().lines().next().map(str::trim_end) == Some("--!nocheck")
            })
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
    check_graph(
        &id,
        path,
        SourceFiles::recording().with_namespaces(namespaces),
    )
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
        files: HashMap::new(),
    };
    let root = match analyzer.module(id, path) {
        Ok(root) => root,
        Err(diagnostic) => return CheckReport::failed(*diagnostic),
    };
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
    fn legacy_nocheck_cycles_do_not_mask_strict_import_cycles() {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("entry.luau");
        let first = dir.path().join("first.lua");
        let second = dir.path().join("second.lua");
        fs::write(
            &entry,
            "--!strict\nlocal value: number = require('./first.lua').value\nreturn value",
        )
        .unwrap();
        fs::write(
            &first,
            "--!nocheck\nlocal function later() return require('./second.lua') end\nreturn {value = 42, later = later}",
        )
        .unwrap();
        fs::write(&second, "--!nocheck\nreturn require('./first.lua')").unwrap();
        assert!(crate::check_file_report(&entry, Default::default()).ok);

        fs::write(&second, "--!strict\nreturn require('./first.lua')").unwrap();
        let report = crate::check_file_report(&entry, Default::default());
        assert!(!report.ok);
        assert_eq!(report.diagnostics[0].code, "ImportCycle");
    }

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
