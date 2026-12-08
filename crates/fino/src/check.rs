use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Write},
    ops::Range,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

use crate::modules::{self, ModuleId, ModuleSource, SourceFiles, imports::import_sites};

// Stage just the reachable modules using numeric file names. Only require
// literals change; keep a second set of spans for diagnostics after each edit.
struct Analyzer<'a> {
    dir: &'a Path,
    sources: SourceFiles,
    ids: HashMap<ModuleId, usize>,
    active: Vec<ModuleId>,
    files: HashMap<String, SourceMap>,
}

struct SourceMap {
    path: PathBuf,
    source: Arc<ModuleSource>,
    staged: String,
    edits: Vec<(Range<usize>, Range<usize>)>,
}

impl Analyzer<'_> {
    fn module(&mut self, module_id: &ModuleId, path: &Path) -> Result<usize, String> {
        if let Some(message) = modules::cycle(&self.active, module_id) {
            return Err(message);
        }
        if let Some(id) = self.ids.get(module_id) {
            return Ok(*id);
        }
        let id = self.ids.len();
        self.ids.insert(module_id.clone(), id);
        self.active.push(module_id.clone());
        let module = self.sources.read(module_id)?;
        if id != 0 && module.is_script() {
            return Err(modules::script_import_error(path));
        }
        let text = module.luau();
        let mut staged = String::new();
        let mut edits = Vec::new();
        let mut copied = 0;
        let diagnostic = |span, message: String| module.diagnostic(path, span, &message);
        let imports = import_sites(text).map_err(|error| {
            let (start, end) = error.range();
            diagnostic(
                start.bytes()..end.bytes(),
                format!("cannot parse module: {}", error.error_message()),
            )
        })?;
        for (literal, spec) in imports {
            let child = self
                .sources
                .resolve(module_id, &spec)
                .map_err(|message| diagnostic(literal.clone(), message))?;
            let child_id = self.module(&child, child.as_ref())?;
            staged.push_str(&text[copied..literal.start]);
            let start = staged.len();
            staged.push_str(&format!("\"./{child_id}\""));
            copied = literal.end;
            edits.push((start..staged.len(), literal));
        }
        staged.push_str(&text[copied..]);
        let name = format!("{id}.luau");
        fs::write(self.dir.join(&name), &staged)
            .map_err(|e| format!("could not stage {}: {e}", path.display()))?;
        self.files.insert(
            name,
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

    fn remap(&self, diagnostic: &str) -> Option<String> {
        let (location, message) = diagnostic.split_once("): ")?;
        let (name, coordinates) = location.rsplit_once('(')?;
        let (line, column) = coordinates.split_once(',')?;
        let file = self.files.get(Path::new(name).file_name()?.to_str()?)?;
        let line = line.parse::<usize>().ok()?.checked_sub(1)?;
        let column = column.parse::<usize>().ok()?.checked_sub(1)?;
        let start = file
            .staged
            .split_inclusive('\n')
            .take(line)
            .map(str::len)
            .sum::<usize>();
        let offset = start.checked_add(column)?;
        let emitted = match file
            .edits
            .iter()
            .rev()
            .find(|(staged, _)| staged.start <= offset)
        {
            None => offset,
            Some((staged, original)) if offset >= staged.end => {
                original.end + (offset - staged.end)
            }
            Some((_, original)) => original.start,
        };
        let original = match &file.source.generated {
            Some(generated) => match generated
                .spans
                .iter()
                .find(|(range, _)| range.contains(&emitted))
            {
                Some((_, original)) => original.clone(),
                None => {
                    return Some(format!(
                        "generated Luau for {}({coordinates}): {message}",
                        file.path.display()
                    ));
                }
            },
            None => {
                let width = file
                    .source
                    .original
                    .get(emitted..)?
                    .chars()
                    .next()
                    .map_or(0, char::len_utf8);
                emitted..emitted + width
            }
        };
        modules::source_diagnostic(&file.path, &file.source.original, original, message)
    }
}

pub(crate) fn check_file(path: &Path, mcp: bool) -> Result<(), String> {
    check_graph(
        &ModuleId::file(path)?,
        path,
        SourceFiles::recording().with_mcp(mcp),
    )
}

pub(crate) fn check_inline(
    language: crate::InlineLanguage,
    text: &str,
    mcp: bool,
) -> Result<(), String> {
    let id = ModuleId::Inline(language);
    check_graph(
        &id,
        id.as_ref(),
        SourceFiles::for_inline(language, text)?.with_mcp(mcp),
    )
}

fn check_graph(id: &ModuleId, path: &Path, sources: SourceFiles) -> Result<(), String> {
    let dir =
        tempfile::tempdir().map_err(|e| format!("could not create analyzer directory: {e}"))?;
    let mut analyzer = Analyzer {
        dir: dir.path(),
        sources,
        ids: HashMap::new(),
        active: Vec::new(),
        files: HashMap::new(),
    };
    let mut roots = vec![analyzer.module(id, path)?];
    // Macro imports disappear from emitted Luau. Stage their original compiled
    // snapshots as additional analyzer roots. Following a transformer’s static
    // imports can discover more phase-only modules, including nested macros.
    loop {
        let mut additional = analyzer.sources.modules();
        additional.retain(|id| !analyzer.ids.contains_key(id));
        if additional.is_empty() {
            break;
        }
        additional.sort();
        for id in additional {
            if !analyzer.ids.contains_key(&id) {
                roots.push(analyzer.module(&id, id.as_ref())?);
            }
        }
    }
    let output = Command::new("luau-analyze")
        .current_dir(dir.path())
        .args(roots.iter().map(|id| format!("{id}.luau")))
        .output()
        .map_err(|e| format!("could not run luau-analyze: {e}"))?;
    let mut messages = Vec::new();
    let mut seen = HashSet::new();
    for stream in [&output.stderr, &output.stdout] {
        for line in String::from_utf8_lossy(stream).lines() {
            // A helper imported by several analyzer roots can be reported once per root.
            match analyzer.remap(line) {
                Some(message) if seen.insert(message.clone()) => messages.push(message),
                Some(_) => {}
                None => messages.push(line.to_owned()),
            }
        }
    }
    if output.status.success() {
        let mut stderr = io::stderr().lock();
        for message in messages {
            writeln!(stderr, "{message}").map_err(|error| format!("stderr: {error}"))?;
        }
        Ok(())
    } else if messages.is_empty() {
        Err(format!("luau-analyze exited with {}", output.status))
    } else {
        Err(messages.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::check_file;

    #[test]
    fn malformed_handwritten_import_reports_its_own_file_and_token() {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("entry.clj");
        fs::write(&entry, "(require \"./helper\")").unwrap();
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
        fs::write(dir.path().join("child.clj"), "\n(require \"./same\")").unwrap();
        fs::write(&entry, "return require(\"./child\")").unwrap();
        let msg = check_file(&entry).unwrap_err();
        assert!(
            msg.contains("child.clj:2:10: ambiguous module \"./same\""),
            "{msg}"
        );
        assert!(msg.ends_with("         ^^^^^^^^"), "{msg}");
    }
    #[test]
    fn imported_fino_expands_macros_and_maps_errors_to_the_original_input() {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("entry.luau");
        let mapped = dir.path().join("mapped.clj");
        fs::write(&entry, "--!strict\nreturn require('./mapped')").unwrap();
        fs::write(
            dir.path().join("forms.clj"),
            "{:identity (fn [^any syntax ^any call] (get call.items 2))}",
        )
        .unwrap();
        let source = "(require-macros \"./forms\" [identity])\n(defn twice [^number n] (* n 2))\n(fn [] (twice (identity \"bad\")))";
        fs::write(&mapped, source).unwrap();
        let msg = check_file(&entry).unwrap_err();
        assert!(
            msg.contains("mapped.clj:3:25: TypeError:")
                && msg.contains("\"bad\"")
                && msg.contains("^^^^^"),
            "{msg}"
        );
        fs::write(&mapped, source.replace("\"bad\"", "5")).unwrap();
        check_file(&entry).unwrap();
    }
    #[test]
    fn check_includes_type_errors_in_macro_only_dependencies() {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("entry.clj");
        let helper = dir.path().join("typed.luau");
        fs::write(
            &entry,
            "(require-macros \"./forms\" [identity])\n(identity (error \"entry body must not run\"))",
        ).unwrap();
        fs::write(
            dir.path().join("forms.clj"),
            "(let [load-helper (require \"./loader\")]\n  {:identity (fn [^any s ^any call] (load-helper) (get call.items 2))})",
        ).unwrap();
        // The Luau helper is selected by a runtime expression in the expansion
        // VM, which the literal import scanner cannot discover on its own.
        fs::write(
            dir.path().join("loader.luau"),
            "--!nocheck\nreturn function() return require('./' .. 'typed') end",
        )
        .unwrap();
        fs::write(
            &helper,
            "--!strict\nlocal count: number = \"oops\"\nreturn count",
        )
        .unwrap();
        let error = check_file(&entry).unwrap_err();
        assert!(error.contains("typed.luau:2:23: TypeError:"), "{error}");
        assert_eq!(error.matches("TypeError:").count(), 1, "{error}");
        fs::write(&helper, "--!strict\nlocal count: number = 2\nreturn count").unwrap();
        check_file(&entry).unwrap();
    }
}
