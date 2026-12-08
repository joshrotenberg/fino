//! File and standard-library modules share one cache per VM. Each chunk owns its require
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
    Entry, compiler,
    frontend::{Definition, Generated},
    introspection, stdlib,
};

pub(crate) mod imports;

const EXTENSIONS: [&str; 3] = ["clj", "luau", "lua"];

#[derive(Clone, Debug, Hash, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum ModuleId {
    File(PathBuf),
    Standard(stdlib::Module),
}

impl ModuleId {
    pub fn native(&self) -> Option<stdlib::NativeModule> {
        match self {
            Self::Standard(module) => module.native(),
            Self::File(_) => None,
        }
    }

    pub fn file(path: &Path) -> Result<Self, String> {
        path.canonicalize()
            .map(Self::File)
            .map_err(|e| format!("{}: {e}", path.display()))
    }
}

impl AsRef<Path> for ModuleId {
    fn as_ref(&self) -> &Path {
        match self {
            Self::File(path) => path,
            Self::Standard(module) => Path::new(module.path()),
        }
    }
}

/// Candidate paths for a literal relative import, in the VM's extension and
/// directory-entry convention. The caller chooses how to open them.
pub fn module_candidates(importer: &Path, spec: &str) -> Result<Vec<PathBuf>, String> {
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
    Ok(if let Some(ext) = requested.extension() {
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
    })
}

fn resolve_recording(
    importer: &Path,
    spec: &str,
    candidates_seen: Option<&Mutex<BTreeSet<PathBuf>>>,
) -> Result<PathBuf, String> {
    let candidates = module_candidates(importer, spec)?;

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
    shebang: bool,
    loaded_bindings: Option<Arc<compiler::LoadedBindings>>,
}

impl ModuleSource {
    pub fn read(path: &Path) -> Result<Self, String> {
        Self::read_with(&ModuleId::File(path.to_owned()), &SourceFiles::default())
    }

    fn read_with(id: &ModuleId, files: &SourceFiles) -> Result<Self, String> {
        let path = id.as_ref();
        let original = match id {
            ModuleId::File(path) => {
                fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?
            }
            ModuleId::Standard(module) => module.source().to_owned(),
        };
        Self::from_text(path, original, files)
    }

    fn from_text(path: &Path, mut original: String, files: &SourceFiles) -> Result<Self, String> {
        let shebang = original.starts_with("#!");
        if shebang {
            // Keep the newline so runtime frames and analyzer locations retain the physical line.
            let end = original.find('\n').unwrap_or(original.len());
            original.replace_range(..end, "");
        }
        let (generated, loaded_bindings) = match path.extension().and_then(|s| s.to_str()) {
            Some("clj" | "fino") => {
                let (code, bindings) = compiler::compile_with_sources(path, &original, files)?;
                (Some(code), bindings.map(Arc::new))
            }
            Some("luau" | "lua") => (None, None),
            _ => {
                return Err(format!(
                    "{}: expected a .fino, .clj, .luau or .lua file",
                    path.display()
                ));
            }
        };
        Ok(Self {
            original,
            generated,
            shebang,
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

    pub fn is_script(&self, path: &Path) -> bool {
        match path.extension().and_then(|ext| ext.to_str()) {
            Some("fino") => true,
            Some("luau") => {
                self.shebang
                    || self
                        .original
                        .lines()
                        .map(str::trim)
                        .find(|line| !line.is_empty() && !line.starts_with("--!"))
                        == Some("-- fino: script")
            }
            _ => false,
        }
    }

    fn function(&self, lua: &Lua, id: &ModuleId, files: &SourceFiles) -> mlua::Result<Function> {
        let path = id.as_ref();
        let chunk_name = if self.generated.is_some() {
            format!("=generated Luau for {}", path.display())
        } else {
            format!("@{}", path.display())
        };
        let chunk_name = introspection::register(
            lua,
            &path.to_string_lossy(),
            chunk_name,
            self.definitions(),
            self.runtime_lines(),
        )?;
        lua.load(self.luau())
            .set_environment(module_environment(lua, id, files)?)
            .set_mode(ChunkMode::Text)
            .set_name(chunk_name)
            .into_function()
    }

    pub fn definitions(&self) -> &[Definition] {
        self.generated
            .as_ref()
            .map_or(&[], |code| &code.definitions)
    }

    pub fn runtime_lines(&self) -> Vec<usize> {
        self.generated
            .as_ref()
            .map_or_else(Vec::new, |code| code.runtime_lines(&self.original))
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
type Snapshots = HashMap<ModuleId, Arc<ModuleSource>>;

/// Host-provided names for source modules. Build one registry and use it for
/// the checker and each VM that runs the same scripts.
#[derive(Clone, Default)]
pub struct ModuleAliases(Arc<HashMap<String, PathBuf>>);

impl ModuleAliases {
    pub fn register(&mut self, name: &str, source: &Path) -> Result<(), String> {
        if !name.starts_with('@') || name.len() == 1 {
            return Err(format!("expected an @ module alias, got {name:?}"));
        }
        if stdlib::Module::named(name).is_some() || self.0.contains_key(name) {
            return Err(format!("module alias already defined: {name}"));
        }
        let path = std::path::absolute(source).map_err(|e| format!("{}: {e}", source.display()))?;
        Arc::make_mut(&mut self.0).insert(name.to_owned(), path);
        Ok(())
    }

    /// Install before loading modules. A VM keeps this snapshot for its lifetime.
    pub fn install(&self, lua: &Lua) -> mlua::Result<()> {
        if lua.app_data_ref::<Self>().is_some() {
            return Err(Error::runtime(
                "this VM already has a module alias registry",
            ));
        }
        lua.set_app_data(self.clone());
        Ok(())
    }

    /// Check with the same names while leaving runtime entry points dormant.
    pub fn check_file(&self, path: &Path) -> Result<(), String> {
        crate::check::check_file_with_aliases(path, self)
    }

    pub fn check_inline(
        &self,
        language: crate::InlineLanguage,
        source: &str,
    ) -> Result<(), String> {
        let path = language.path();
        let mut files = SourceFiles::recording();
        files.aliases = self.clone();
        let module = ModuleSource::from_text(path, source.to_owned(), &files)?;
        let id = ModuleId::File(path.to_owned());
        files
            .snapshots
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .insert(id.clone(), Arc::new(module));
        crate::check::check_graph(path, &id, files)
    }
}

#[derive(Clone, Default)]
pub(crate) struct SourceFiles {
    pub(crate) aliases: ModuleAliases,
    snapshots: Option<Arc<Mutex<Snapshots>>>,
    candidates: Option<Arc<Mutex<BTreeSet<PathBuf>>>>,
}

impl SourceFiles {
    pub(crate) fn for_vm(lua: &Lua) -> Self {
        Self {
            aliases: lua
                .app_data_ref::<ModuleAliases>()
                .map(|a| a.clone())
                .unwrap_or_default(),
            ..Self::default()
        }
    }

    pub fn recording() -> Self {
        Self {
            snapshots: Some(Arc::default()),
            ..Self::default()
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
        paths.extend(self.modules().into_iter().filter_map(|id| match id {
            ModuleId::File(path) => Some(path),
            ModuleId::Standard(_) => None,
        }));
        paths.into_iter().collect()
    }

    pub fn resolve(&self, importer: &ModuleId, spec: &str) -> Result<ModuleId, String> {
        if let Some(module) = stdlib::Module::named(spec) {
            return Ok(ModuleId::Standard(module));
        }
        if let Some(path) = self.aliases.0.get(spec) {
            return ModuleId::file(path);
        }
        match importer {
            ModuleId::File(path) => self.resolve_relative(path, spec),
            ModuleId::Standard(_) => Err(format!("unknown standard-library dependency {spec:?}")),
        }
    }

    pub fn resolve_relative(&self, importer: &Path, spec: &str) -> Result<ModuleId, String> {
        resolve_recording(importer, spec, self.candidates.as_deref()).map(ModuleId::File)
    }

    pub fn modules(&self) -> Vec<ModuleId> {
        self.snapshots
            .as_ref()
            .map(|s| s.lock().unwrap().keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn read(&self, id: &ModuleId) -> Result<Arc<ModuleSource>, String> {
        if let Some(snapshots) = &self.snapshots
            && let Some(source) = snapshots.lock().unwrap().get(id)
        {
            return Ok(source.clone());
        }
        // Compiling this file can recursively request other snapshots.
        let source = Arc::new(ModuleSource::read_with(id, self)?);
        if let Some(snapshots) = &self.snapshots {
            snapshots.lock().unwrap().insert(id.clone(), source.clone());
        }
        Ok(source)
    }
}

pub(crate) fn cycle<T: AsRef<Path> + PartialEq>(stack: &[T], path: &T) -> Option<String> {
    let start = stack.iter().position(|ancestor| ancestor == path)?;
    let chain = stack[start..]
        .iter()
        .chain([path])
        .map(AsRef::as_ref)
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
    values: HashMap<ModuleId, LoadedModule>,
    active: Vec<ModuleId>,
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
    let id = ModuleId::file(path).map_err(Error::runtime)?;
    eval_with_sources(lua, &id, &SourceFiles::for_vm(lua))
}

pub(crate) fn load_entry(lua: &Lua, path: &Path) -> mlua::Result<Entry> {
    let id = ModuleId::file(path).map_err(Error::runtime)?;
    let files = SourceFiles::for_vm(lua);
    let mut entry_source = None;
    if id
        .as_ref()
        .extension()
        .is_some_and(|ext| ext == "luau" || ext == "fino")
    {
        let cache = ModuleCache::for_vm(lua)?;
        {
            let state = cache.borrow::<ModuleCache>()?;
            if let Some(module) = state.values.get(&id) {
                return crate::module_exports(path, module.value.clone()).map(Entry::Module);
            }
            if let Some(error) = cycle(&state.active, &id) {
                return Err(Error::runtime(error));
            }
        }
        let source = files.read(&id).map_err(Error::runtime)?;
        if source.is_script(id.as_ref()) {
            return source.function(lua, &id, &files).map(Entry::Script);
        }
        entry_source = Some(source);
    }
    let exports = eval_module(lua, &id, &files, entry_source)?;
    crate::module_exports(path, exports).map(Entry::Module)
}

pub(crate) fn load_inline(
    lua: &Lua,
    language: crate::InlineLanguage,
    source: &str,
) -> mlua::Result<Function> {
    let files = SourceFiles::for_vm(lua);
    let path = language.path();
    let module =
        ModuleSource::from_text(path, source.to_owned(), &files).map_err(Error::runtime)?;
    module.function(lua, &ModuleId::File(path.to_owned()), &files)
}

pub(crate) fn script_import_error(path: &Path) -> String {
    format!(
        "{}: top-level Luau scripts must be run as entries",
        path.display()
    )
}

pub(crate) fn eval_with_sources(
    lua: &Lua,
    id: &ModuleId,
    files: &SourceFiles,
) -> mlua::Result<Value> {
    eval_module(lua, id, files, None)
}

fn eval_module(
    lua: &Lua,
    id: &ModuleId,
    files: &SourceFiles,
    entry_source: Option<Arc<ModuleSource>>,
) -> mlua::Result<Value> {
    let path = id.as_ref();
    let cache = ModuleCache::for_vm(lua)?;
    {
        let mut state = cache.borrow_mut::<ModuleCache>()?;
        if let Some(value) = state.values.get(id) {
            return Ok(value.value.clone());
        }
        if let Some(error) = cycle(&state.active, id) {
            return Err(Error::runtime(error));
        }
        state.active.push(id.clone());
    }
    let _loading = Loading(&cache);
    let source = entry_source.map_or_else(|| files.read(id), Ok);
    // The compiler uses source diagnostics. Restore typed cancellation if a
    // Ctrl-C interrupted a macro VM during expansion.
    crate::InterruptHandle::check_active()?;
    let source = source.map_err(Error::runtime)?;
    let export = if let Some(native) = id.native() {
        Value::Table(native.initialize(lua)?)
    } else {
        if source.is_script(path) {
            return Err(Error::runtime(script_import_error(path)));
        }
        let mut values: MultiValue = source.function(lua, id, files)?.call(())?;
        if values.len() > 1 {
            return Err(Error::runtime(format!(
                "{}: module must return a single export",
                path.display()
            )));
        }
        values.pop_front().unwrap_or(Value::Nil)
    };
    cache.borrow_mut::<ModuleCache>()?.values.insert(
        id.clone(),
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
        .get(&ModuleId::File(canonical.to_owned()))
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
    module_environment(lua, &ModuleId::File(canonical.to_owned()), files)
}

fn module_environment(lua: &Lua, id: &ModuleId, files: &SourceFiles) -> mlua::Result<Table> {
    let importer = id.clone();
    let files = files.clone();
    let require = lua.create_function(move |lua, spec: String| {
        if spec.starts_with('@')
            && stdlib::Module::named(&spec).is_none()
            && !files.aliases.0.contains_key(&spec)
        {
            let host_require: Function = lua.globals().get("require")?;
            return host_require.call::<Value>(spec);
        }
        let id = files
            .resolve(&importer, &spec)
            .map_err(|e| Error::runtime(format!("{}: {e}", importer.as_ref().display())))?;
        eval_with_sources(lua, &id, &files)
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
    fn initializer_errors_report_fino_and_handwritten_source_lines() -> mlua::Result<()> {
        let temp = tempfile::tempdir()?;
        let dialect = temp.path().join("caller.clj");
        let native = temp.path().join("helper.luau");
        let vm = Lua::new();
        fs::write(&dialect, "\n\n\n(error \"broken\")")?;
        let path = dialect.canonicalize()?;
        let message = crate::load_module(&vm, &dialect).unwrap_err().to_string();
        assert!(
            message.contains(&format!("{}:4: broken", path.display())),
            "{message}"
        );
        fs::write(&native, "--!strict\nerror('broken')")?;
        let path = native.canonicalize()?;
        let raw = eval_file(&vm, &native).unwrap_err().to_string();
        let message = crate::load_module(&vm, &native).unwrap_err().to_string();
        assert_eq!(raw, message);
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
    fn file_aliases_share_the_relative_module_cache_and_checker_graph() {
        let dir = tempfile::tempdir().unwrap();
        let api = dir.path().join("api.luau");
        let entry = dir.path().join("entry.luau");
        fs::write(&api, "return require('./row')").unwrap();
        fs::write(dir.path().join("row.luau"), "return { price = 7 }").unwrap();
        fs::write(
            &entry,
            "--!strict\nlocal a = require('@app/api')\nassert(a == require('./api'))\nreturn a",
        )
        .unwrap();
        let mut aliases = ModuleAliases::default();
        aliases.register("@app/api", &api).unwrap();
        aliases.check_file(&entry).unwrap();
        let vm = Lua::new();
        aliases.install(&vm).unwrap();
        let module = crate::load_module(&vm, &entry).unwrap();
        assert_eq!(module.get::<u32>("price").unwrap(), 7);

        fs::write(
            &entry,
            "--!strict\nlocal price: string = require('@app/api').price\nreturn price",
        )
        .unwrap();
        let error = aliases.check_file(&entry).unwrap_err();
        assert!(
            error.contains("entry.luau:2:") && error.contains("number"),
            "{error}"
        );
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
