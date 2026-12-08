//! Relative file modules share one cache per VM. Each chunk owns its require
//! binding so that functions can import siblings even after the chunk returns.
use std::{
    collections::{BTreeSet, HashMap},
    fs, io,
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use mlua::{AnyUserData, Error, Function, Lua, MultiValue, Table, Value, chunk::ChunkMode};

use crate::{
    compiler,
    frontend::{Definition, Generated},
    introspection,
};

pub(crate) mod imports;

const EXTENSIONS: [&str; 3] = ["clj", "luau", "lua"];

pub(crate) fn resolve(importer: &Path, spec: &str) -> Result<PathBuf, String> {
    resolve_recording(importer, spec, None)
}

fn resolve_recording(
    importer: &Path,
    spec: &str,
    candidates_seen: Option<&Mutex<BTreeSet<PathBuf>>>,
) -> Result<PathBuf, String> {
    if !(spec.starts_with("./") || spec.starts_with("../"))
        || spec.contains('\\')
        || spec.chars().any(char::is_control)
    {
        return Err(format!(
            "unsupported module path {spec:?}; use a relative file path"
        ));
    }
    let requested = importer
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(spec);
    let candidates = if let Some(ext) = requested.extension() {
        if !EXTENSIONS.iter().any(|allowed| ext == *allowed) {
            return Err(format!("unsupported module extension in {spec:?}"));
        }
        vec![requested]
    } else {
        EXTENSIONS
            .into_iter()
            .flat_map(|ext| {
                [
                    requested.with_extension(ext),
                    requested.join("init").with_extension(ext),
                ]
            })
            .collect()
    };

    if let Some(seen) = candidates_seen {
        seen.lock().unwrap().extend(candidates.iter().cloned());
    }
    let mut found = BTreeSet::new();
    for path in candidates {
        match fs::metadata(&path) {
            Ok(meta) if meta.is_file() => {
                found.insert(
                    path.canonicalize()
                        .map_err(|e| format!("{}: {e}", path.display()))?,
                );
            }
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    match found.len() {
        0 => Err(format!("module {spec:?} not found")),
        1 => Ok(found.pop_first().unwrap()),
        _ => Err(format!(
            "ambiguous module {spec:?}; use an explicit file path"
        )),
    }
}

/// The checker and VM read the same source and run the same expansion and lowering.
pub(crate) struct ModuleSource {
    pub original: String,
    pub generated: Option<Generated>,
    loaded_bindings: Option<Arc<compiler::LoadedBindings>>,
}

impl ModuleSource {
    pub fn read(path: &Path) -> Result<Self, String> {
        Self::read_with(path, &SourceFiles::default())
    }

    fn read_with(path: &Path, files: &SourceFiles) -> Result<Self, String> {
        let original = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (generated, loaded_bindings) = match path.extension().and_then(|s| s.to_str()) {
            Some("clj") => {
                let (code, bindings) = compiler::compile_with_sources(path, &original, files)?;
                (Some(code), bindings.map(Arc::new))
            }
            Some("luau" | "lua") => (None, None),
            _ => {
                return Err(format!(
                    "{}: expected a .clj, .luau or .lua file",
                    path.display()
                ));
            }
        };
        Ok(Self {
            original,
            generated,
            loaded_bindings,
        })
    }

    pub fn diagnostic(&self, path: &Path, span: Range<usize>, message: &str) -> String {
        let original = match &self.generated {
            Some(generated) => generated
                .spans
                .iter()
                .find(|(emitted, _)| emitted.contains(&span.start))
                .map(|(_, origin)| origin.clone()),
            None => Some(span),
        };
        original
            .and_then(|origin| source_diagnostic(path, &self.original, origin, message))
            .unwrap_or_else(|| format!("{}: {message}", path.display()))
    }

    pub fn luau(&self) -> &str {
        self.generated
            .as_ref()
            .map_or(&self.original, |code| &code.text)
    }

    pub fn definitions(&self) -> &[Definition] {
        self.generated
            .as_ref()
            .map_or(&[], |code| &code.definitions)
    }
}

pub(crate) fn source_diagnostic(
    path: &Path,
    source: &str,
    original: Range<usize>,
    message: &str,
) -> Option<String> {
    let before = source.get(..original.start)?;
    let line_number = before.bytes().filter(|&b| b == b'\n').count() + 1;
    let prefix = before.rsplit('\n').next()?;
    let source_line = source[original.start - prefix.len()..].split('\n').next()?;
    let token = source.get(original)?.split('\n').next()?;
    let padding: String = prefix
        .chars()
        .map(|c| if c == '\t' { '\t' } else { ' ' })
        .collect();
    let underline = "^".repeat(token.chars().count().max(1));
    Some(format!(
        "{}:{line_number}:{}: {message}\n{source_line}\n{padding}{underline}",
        path.display(),
        prefix.chars().count() + 1
    ))
}

// A single check owns the exact source snapshots compiled in either phase.
// Recording them also discovers dynamically selected helpers that were loaded
// by a macro even when the call disappears from the expanded runtime program.
type Snapshots = HashMap<PathBuf, Arc<ModuleSource>>;

#[derive(Clone, Default)]
pub(crate) struct SourceFiles {
    snapshots: Option<Arc<Mutex<Snapshots>>>,
    candidates: Option<Arc<Mutex<BTreeSet<PathBuf>>>>,
}

impl SourceFiles {
    pub fn recording() -> Self {
        Self {
            snapshots: Some(Arc::default()),
            candidates: None,
        }
    }

    pub fn for_bundle() -> Self {
        Self {
            candidates: Some(Arc::default()),
            ..Self::recording()
        }
    }

    pub fn protected_inputs(&self) -> Vec<PathBuf> {
        let mut paths = self
            .candidates
            .as_ref()
            .map(|c| c.lock().unwrap().clone())
            .unwrap_or_default();
        paths.extend(self.paths());
        paths.into_iter().collect()
    }

    pub fn resolve(&self, importer: &Path, spec: &str) -> Result<PathBuf, String> {
        resolve_recording(importer, spec, self.candidates.as_deref())
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        self.snapshots
            .as_ref()
            .map(|s| s.lock().unwrap().keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn read(&self, canonical: &Path) -> Result<Arc<ModuleSource>, String> {
        if let Some(snapshots) = &self.snapshots
            && let Some(source) = snapshots.lock().unwrap().get(canonical)
        {
            return Ok(source.clone());
        }
        // Compiling this file can recursively request other snapshots.
        let source = Arc::new(ModuleSource::read_with(canonical, self)?);
        if let Some(snapshots) = &self.snapshots {
            snapshots
                .lock()
                .unwrap()
                .insert(canonical.to_owned(), source.clone());
        }
        Ok(source)
    }
}

pub(crate) fn cycle(stack: &[PathBuf], path: &Path) -> Option<String> {
    let start = stack.iter().position(|ancestor| ancestor == path)?;
    let chain = stack[start..]
        .iter()
        .map(PathBuf::as_path)
        .chain([path])
        .map(|file| file.display().to_string())
        .collect::<Vec<_>>()
        .join(" -> ");
    Some(format!("cyclic import: {chain}"))
}

struct LoadedModule {
    value: Value,
    bindings: Option<Arc<compiler::LoadedBindings>>,
}

#[derive(Default)]
struct ModuleCache {
    values: HashMap<PathBuf, LoadedModule>,
    active: Vec<PathBuf>,
}

impl ModuleCache {
    fn for_vm(lua: &Lua) -> mlua::Result<AnyUserData> {
        const KEY: &str = "fino::file_modules";
        if let Some(cache) = lua.named_registry_value::<Option<AnyUserData>>(KEY)? {
            return Ok(cache);
        }
        let cache = lua.create_any_userdata(Self::default())?;
        lua.set_named_registry_value(KEY, &cache)?;
        Ok(cache)
    }
}

// Clear the in-progress marker even if a Rust host callback unwinds.
struct Loading<'a>(&'a AnyUserData);
impl Drop for Loading<'_> {
    fn drop(&mut self) {
        self.0.borrow_mut::<ModuleCache>().unwrap().active.pop();
    }
}

pub(crate) fn eval_file(lua: &Lua, path: &Path) -> mlua::Result<Value> {
    eval_with_sources(lua, path, &SourceFiles::default())
}

pub(crate) fn eval_with_sources(
    lua: &Lua,
    path: &Path,
    files: &SourceFiles,
) -> mlua::Result<Value> {
    let canonical = path
        .canonicalize()
        .map_err(|e| Error::runtime(format!("{}: {e}", path.display())))?;
    let cache = ModuleCache::for_vm(lua)?;
    {
        let mut state = cache.borrow_mut::<ModuleCache>()?;
        if let Some(value) = state.values.get(&canonical) {
            return Ok(value.value.clone());
        }
        if let Some(error) = cycle(&state.active, &canonical) {
            return Err(Error::runtime(error));
        }
        state.active.push(canonical.clone());
    }
    let _loading = Loading(&cache);
    let source = files.read(&canonical);
    // The compiler uses source diagnostics. Restore typed cancellation if a
    // Ctrl-C interrupted a macro VM during expansion.
    crate::InterruptHandle::check_active()?;
    let source = source.map_err(Error::runtime)?;
    let env = environment(lua, &canonical, files)?;
    let chunk_name = if source.generated.is_some() {
        format!("=generated Luau for {}", canonical.display())
    } else {
        format!("@{}", canonical.display())
    };
    let chunk_name = introspection::register(
        lua,
        &canonical.to_string_lossy(),
        chunk_name,
        source.definitions(),
    )?;
    let mut values: MultiValue = lua
        .load(source.luau())
        .set_environment(env)
        .set_mode(ChunkMode::Text)
        .set_name(chunk_name)
        .call(())?;
    if values.len() > 1 {
        return Err(Error::runtime(format!(
            "{}: module must return a single export",
            canonical.display()
        )));
    }
    let export = values.pop_front().unwrap_or(Value::Nil);
    cache.borrow_mut::<ModuleCache>()?.values.insert(
        canonical,
        LoadedModule {
            value: export.clone(),
            bindings: source.loaded_bindings.clone(),
        },
    );
    Ok(export)
}

pub(crate) fn loaded_bindings(
    lua: &Lua,
    canonical: &Path,
    exports: &Table,
) -> mlua::Result<Arc<compiler::LoadedBindings>> {
    let cache = ModuleCache::for_vm(lua)?;
    let state = cache.borrow::<ModuleCache>()?;
    let module = state
        .values
        .get(canonical)
        .filter(|m| {
            m.value
                .as_table()
                .is_some_and(|t| t.to_pointer() == exports.to_pointer())
        })
        .ok_or_else(|| {
            Error::runtime(
                "reload requires the module export table loaded from this entry in the same VM",
            )
        })?;
    module.bindings.clone().ok_or_else(|| {
        Error::runtime("reload requires a literal export map in the originally loaded Fino module")
    })
}

/// Give each chunk its own bindings and a require relative to the entry file.
pub(crate) fn environment(lua: &Lua, canonical: &Path, files: &SourceFiles) -> mlua::Result<Table> {
    let importer = canonical.to_path_buf();
    let files = files.clone();
    let require = lua.create_function(move |lua, spec: String| {
        if spec.starts_with('@') {
            let host_require: Function = lua.globals().get("require")?;
            return host_require.call::<Value>(spec);
        }
        let path = files
            .resolve(&importer, &spec)
            .map_err(|e| Error::runtime(format!("{}: {e}", importer.display())))?;
        eval_with_sources(lua, &path, &files)
    })?;
    environment_with_require(lua, require)
}

pub(crate) fn environment_with_require(lua: &Lua, require: Function) -> mlua::Result<Table> {
    let env = lua.create_table()?;
    let globals = lua.globals();
    let meta = lua.create_table()?;
    meta.raw_set("__index", &globals)?;
    env.set_metatable(Some(meta))?;
    env.raw_set("require", require)?;
    Ok(env)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::Table;

    #[test]
    fn runtime_labels_distinguish_generated_luau_from_handwritten_modules() -> mlua::Result<()> {
        let temp = tempfile::tempdir()?;
        let dialect = temp.path().join("caller.clj");
        let native = temp.path().join("helper.luau");
        let vm = Lua::new();
        fs::write(&dialect, r#"(error "broken")"#)?;
        let path = dialect.canonicalize()?;
        let message = eval_file(&vm, &dialect).unwrap_err().to_string();
        assert!(
            message.contains(&format!("generated Luau for {}:", path.display())),
            "{message}"
        );
        fs::write(&native, "--!strict\nerror('broken')")?;
        let path = native.canonicalize()?;
        let message = eval_file(&vm, &native).unwrap_err().to_string();
        assert!(
            message.contains(&format!("{}:2:", path.display())),
            "{message}"
        );
        assert!(!message.contains("generated Luau"), "{message}");
        Ok(())
    }

    #[test]
    fn delayed_relative_imports_share_only_their_vms_cache() -> mlua::Result<()> {
        let dir = tempfile::tempdir()?;
        let entry = dir.path().join("entry.luau");
        fs::write(&entry, "return function() return require('./sub') end")?;
        fs::create_dir(dir.path().join("sub"))?;
        fs::write(dir.path().join("sub/init.lua"), "return require('../row')")?;
        fs::write(dir.path().join("row.clj"), "{:words 2}")?;
        let vm = Lua::new();
        let original: Function = vm.globals().get("require")?;
        let Value::Function(later) = eval_file(&vm, &entry)? else {
            panic!()
        };
        let row: Table = later.call(())?;
        row.set("words", 7)?;
        assert_eq!(
            row,
            eval_file(&vm, &dir.path().join("row.clj"))?
                .as_table()
                .unwrap()
                .clone()
        );
        assert_eq!(later.call::<Table>(())?.get::<i64>("words")?, 7);
        assert_eq!(vm.globals().get::<Function>("require")?, original);
        let other = Lua::new();
        let Value::Function(later) = eval_file(&other, &entry)? else {
            panic!()
        };
        assert_eq!(later.call::<Table>(())?.get::<i64>("words")?, 2);
        Ok(())
    }

    #[test]
    fn absolute_module_aliases_use_the_host_registry() -> mlua::Result<()> {
        let dir = tempfile::tempdir()?;
        let entry = dir.path().join("entry.lua");
        fs::write(&entry, "return require('@fino/sample')")?;
        let vm = Lua::new();
        let service = vm.create_table()?;
        vm.register_module("@fino/sample", service.clone())?;
        assert_eq!(eval_file(&vm, &entry)?, Value::Table(service));
        Ok(())
    }

    #[test]
    fn cycles_name_the_import_chain_and_failures_can_be_retried() -> mlua::Result<()> {
        let temp = tempfile::tempdir()?;
        let a = temp.path().join("a.lua");
        let b = temp.path().join("b.lua");
        fs::write(&a, "return require('./b')")?;
        fs::write(&b, "return require('./a')")?;
        let vm = Lua::new();
        let error = eval_file(&vm, &a).unwrap_err().to_string();
        assert!(
            error.contains("cyclic import:") && error.contains("b.lua ->"),
            "{error}"
        );
        fs::write(b, "return true")?;
        assert_eq!(eval_file(&vm, &a)?, Value::Boolean(true));
        Ok(())
    }
}
