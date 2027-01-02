use std::{
    collections::{HashMap, HashSet},
    fmt,
    io::{self, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
};

use full_moon::{
    LuaVersion,
    tokenizer::{Lexer, LexerResult, TokenType},
};
use regex::{Captures, Regex};
use serde::Serialize;

use crate::{
    modules::{self, ModuleId, ModuleSource, SourceFiles, imports::import_sites},
    stdlib,
};

mod cycles;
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
    files: HashMap<usize, SourceMap>,
    postorder: Vec<usize>,
}

struct SourceMap {
    path: PathBuf,
    source: Arc<ModuleSource>,
    staged: String,
    edits: Vec<(Range<usize>, Range<usize>)>,
    imports: Vec<Dependency>,
    cycle_mode: CycleMode,
}

struct Dependency {
    target: usize,
    deferred: bool,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum CycleMode {
    Checked,
    ConvertedLua,
    UntypedLuaPackage,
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
    fn module(&mut self, module_id: &ModuleId, path: &Path) -> Result<usize, Box<CheckDiagnostic>> {
        if let Some(id) = self.ids.get(module_id) {
            return Ok(*id);
        }
        let id = self.ids.len();
        self.ids.insert(module_id.clone(), id);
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
        let mut dependencies = Vec::new();
        let mut copied = 0;
        let marker = if matches!(module_id, ModuleId::File(_)) {
            converted_lua_marker(text)
        } else {
            None
        };
        let cycle_mode = if marker.is_some() {
            CycleMode::ConvertedLua
        } else if self.sources.is_untyped_lua(module_id) {
            if !has_check_mode(text) {
                staged.push_str("--!nocheck\n--!nolint\n");
                edits.push((0..staged.len(), 0..0));
            }
            CycleMode::UntypedLuaPackage
        } else {
            CycleMode::Checked
        };
        // Spans below are in the Luau text, which conversion can make longer.
        let diagnostic = |code, span, message| {
            CheckDiagnostic::error(code, message, None).with_span(
                path,
                &module.original,
                module.original_span(span),
                Underline::Span,
            )
        };
        let imports = import_sites(text, &self.sources, self.sources.is_untyped_lua(module_id))
            .map_err(|error| {
                let (start, end) = error.range();
                diagnostic(
                    "SyntaxError",
                    start.bytes()..end.bytes(),
                    format!("cannot parse module: {}", error.error_message()),
                )
            })?;
        // These as files can import what only they may. The runner and the
        // bundler still refuse it there.
        let private = [
            stdlib::Module::Task,
            stdlib::Module::TaskChannel,
            stdlib::Module::Hash,
        ]
        .into_iter()
        .find(|module| module.source() == text)
        .map(ModuleId::Standard);
        let importer = private.as_ref().unwrap_or(module_id);
        for site in imports {
            let site = site.map_err(|(span, message)| diagnostic("ImportError", span, message))?;
            let child = self
                .sources
                .resolve(importer, &site.spec)
                .map_err(|message| diagnostic("ImportError", site.literal.clone(), message))?;
            let child_id = self.module(&child, child.as_ref())?;
            dependencies.push(Dependency {
                target: child_id,
                deferred: site.deferred,
            });
            staged.push_str(&text[copied..site.literal.start]);
            let start = staged.len();
            staged.push_str(&format!("\"./{child_id}\""));
            copied = site.literal.end;
            edits.push((start..staged.len(), site.literal));
        }
        staged.push_str(&text[copied..]);
        if let Some(marker) = marker {
            // Translate the emitted marker without changing any diagnostic offsets.
            let directive = format!("{:width$}", "--!nocheck", width = marker.len());
            staged.replace_range(marker, &directive);
        }
        self.files.insert(
            id,
            SourceMap {
                path: path.to_owned(),
                source: module,
                staged,
                edits,
                imports: dependencies,
                cycle_mode,
            },
        );
        self.postorder.push(id);
        Ok(id)
    }

    fn import_cycle(&self) -> Option<CheckDiagnostic> {
        let cycle = cycles::find_cycle(&self.files, &self.postorder)?;
        // The entry's diagnostic path can differ from its resolved module identity.
        let paths: HashMap<_, _> = self
            .ids
            .iter()
            .map(|(module, &id)| (id, module.as_ref()))
            .collect();
        let chain = cycle
            .iter()
            .map(|id| paths[id].display().to_string())
            .collect::<Vec<_>>()
            .join(" -> ");
        Some(CheckDiagnostic::error(
            "ImportCycle",
            format!("cyclic import: {chain}"),
            Some(&self.files[&cycle[0]].path),
        ))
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
            diagnostic.message = file.with_source_lines(&diagnostic.message);
            diagnostic.display = format!("{}: {}", diagnostic.code, diagnostic.message);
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

fn converted_lua_marker(source: &str) -> Option<Range<usize>> {
    const AOT_MARKER: &str = "-- fino: aot";
    let leading = source.trim_start();
    if leading.lines().next().map(str::trim_end) != Some(AOT_MARKER) {
        return None;
    }
    let start = source.len() - leading.len();
    Some(start..start + AOT_MARKER.len())
}

impl SourceMap {
    /// Some messages also name a second line, as in "previously defined at
    /// line 3". In a Taro file, make that a line of the file.
    fn with_source_lines(&self, message: &str) -> String {
        static LINE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\b(at|on) line ([0-9]+)").unwrap());
        let lines = self.source.taro_lines();
        LINE.replace_all(message, |found: &Captures<'_>| {
            let line = found[2].parse::<usize>().ok();
            match line.and_then(|line| lines.get(line.checked_sub(1)?)) {
                Some(line) => format!("{} line {line}", &found[1]),
                None => found[0].to_owned(),
            }
        })
        .into_owned()
    }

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
        let emitted = self.source.original_offset(emitted);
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

/// The parser and the analyzer recurse with the source. Their own stack keeps
/// the result independent of the thread that asks for the check.
const STACK_SIZE: usize = 8 * 1024 * 1024;

fn check_graph(id: &ModuleId, path: &Path, sources: SourceFiles) -> CheckReport {
    // The playground has no threads. Its link options give the caller this stack.
    if cfg!(target_os = "emscripten") {
        return analyze_graph(id, path, sources);
    }
    std::thread::scope(|scope| {
        let checker = std::thread::Builder::new()
            .name("fino-check".to_owned())
            .stack_size(STACK_SIZE)
            .spawn_scoped(scope, || analyze_graph(id, path, sources));
        match checker.map(|checker| checker.join()) {
            Ok(Ok(report)) => report,
            Ok(Err(panic)) => std::panic::resume_unwind(panic),
            Err(error) => CheckReport::failed(CheckDiagnostic::error(
                "AnalyzerError",
                format!("cannot start the checker: {error}"),
                None,
            )),
        }
    })
}

fn analyze_graph(id: &ModuleId, path: &Path, sources: SourceFiles) -> CheckReport {
    let mut analyzer = Analyzer {
        sources,
        ids: HashMap::new(),
        files: HashMap::new(),
        postorder: Vec::new(),
    };
    let root = match analyzer.module(id, path) {
        Ok(root) => root,
        Err(diagnostic) => return CheckReport::failed(*diagnostic),
    };
    if let Some(diagnostic) = analyzer.import_cycle() {
        return CheckReport::failed(diagnostic);
    }
    let mut sources: Vec<_> = (0..analyzer.files.len())
        .map(|id| native::Input {
            text: analyzer.files[&id].staged.as_str(),
            standard_name: None,
        })
        .collect();
    for (module, &id) in &analyzer.ids {
        if let ModuleId::Standard(module) = module {
            let path = module.path();
            sources[id].standard_name = Some(path.strip_suffix(".luau").unwrap_or(path));
        }
    }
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
    fn converted_lua_accepts_only_cycles_broken_by_a_deferred_import() {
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
            "-- fino: aot\nlocal function later() return require('./second.lua') end\nreturn {value = 42, later = later}",
        )
        .unwrap();
        fs::write(&second, "-- fino: aot\nreturn require('./first.lua')").unwrap();
        assert!(crate::check_file_report(&entry, Default::default()).ok);

        fs::write(
            dir.path().join("third.lua"),
            "-- fino: aot\nreturn function() return require('./first.lua') end",
        )
        .unwrap();
        for import in [
            "require('./second.lua')",
            "(function() return require('./second.lua') end)()",
        ] {
            fs::write(
                &first,
                format!(
                    "-- fino: aot\nlocal function later() return require('./third.lua') end\nreturn {import}, later"
                ),
            )
            .unwrap();
            let report = crate::check_file_report(&entry, Default::default());
            assert!(!report.ok);
            assert_eq!(report.diagnostics[0].code, "ImportCycle");
        }
    }

    #[test]
    fn ordinary_nocheck_lua_keeps_its_cycle_checks() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.lua");
        let second = dir.path().join("second.lua");
        fs::write(&second, "--!nocheck\nreturn require('./first.lua')").unwrap();
        for export in [
            "return require('./second.lua')",
            "return function() return require('./second.lua') end",
        ] {
            fs::write(&first, format!("--!nocheck\n{export}")).unwrap();
            let report = crate::check_file_report(&first, Default::default());
            assert!(!report.ok);
            assert_eq!(report.diagnostics[0].code, "ImportCycle");
        }
    }

    #[test]
    fn mixed_cycles_are_rejected_in_either_import_order() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("a.lua");
        fs::write(
            dir.path().join("c.luau"),
            "--!strict\nreturn function() return require('./b.lua') end",
        )
        .unwrap();
        for marker in ["--!nocheck", "-- fino: aot"] {
            fs::write(
                dir.path().join("b.lua"),
                format!("{marker}\nreturn function() return require('./a.lua') end"),
            )
            .unwrap();
            let diagnostics = [("b.lua", "c.luau"), ("c.luau", "b.lua")].map(|(one, two)| {
                fs::write(
                    &first,
                    format!(
                        "{marker}\nreturn function() require('./{one}'); require('./{two}') end"
                    ),
                )
                .unwrap();
                let report = crate::check_file_report(&first, Default::default());
                assert!(!report.ok);
                assert_eq!(report.diagnostics[0].code, "ImportCycle");
                report.diagnostics[0].clone()
            });
            assert_eq!(diagnostics[0], diagnostics[1]);
        }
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
