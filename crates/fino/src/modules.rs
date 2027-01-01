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

use crate::{InlineLanguage, PreparedEntry, introspection, stdlib, taro};

mod dependencies;
pub(crate) mod imports;

use dependencies::{Dependencies, Target};

const EXTENSIONS: [&str; 3] = ["luau", "lua", "taro"];

/// Observes a freshly compiled filesystem chunk before Fino evaluates it or
/// returns it to the caller. The path is canonical.
pub type FileChunkHook = dyn Fn(&Lua, &Path, &Function) -> mlua::Result<()> + Send + Sync;

struct FileChunkObserver(Option<Arc<FileChunkHook>>);

/// Set or clear the file chunk hook for this VM. Install it before loading the
/// entry point to observe entry scripts and uncached filesystem imports.
/// A hook error aborts that load, which can be retried.
pub fn set_file_chunk_hook(lua: &Lua, hook: Option<Arc<FileChunkHook>>) -> mlua::Result<()> {
    lua.try_set_app_data(FileChunkObserver(hook)).map_err(|_| {
        Error::runtime("cannot set the file chunk hook while VM app data is borrowed")
    })?;
    Ok(())
}

#[derive(Clone, Debug, Hash, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum ModuleId {
    File(PathBuf),
    Inline(InlineLanguage),
    Standard(stdlib::Module),
    Taro(taro::LibraryId),
}

impl ModuleId {
    pub fn native(&self) -> Option<stdlib::NativeModule> {
        match self {
            Self::Standard(module) => module.native(),
            Self::File(_) | Self::Inline(_) | Self::Taro(_) => None,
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
            Self::Inline(language) => language.path(),
            Self::Standard(module) => Path::new(module.path()),
            Self::Taro(library) => Path::new(library.path()),
        }
    }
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
    let is_explicit = candidates.len() == 1;
    for path in candidates {
        // `taro` writes the Luau of `x.taro` to `x.luau`. The Taro file is the
        // source, so it wins, as it does for `taro`.
        if !is_explicit
            && path
                .extension()
                .is_some_and(|extension| extension == "luau")
            && path.with_extension("taro").is_file()
        {
            continue;
        }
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

/// The checker and VM read the same Luau source.
pub(crate) struct ModuleSource {
    pub original: String,
    script: Option<ScriptStyle>,
    taro: Option<taro::Compiled>,
    #[cfg(feature = "lua-conversion")]
    converted: Option<fino_convert::ConvertedModule>,
}

#[derive(Clone, Copy)]
enum ScriptStyle {
    PrintResult,
    ExplicitOutput,
}

impl ModuleSource {
    fn read_with(id: &ModuleId, files: &SourceFiles) -> Result<Self, String> {
        let path = id.as_ref();
        let mut original = match id {
            ModuleId::File(path) => {
                fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?
            }
            ModuleId::Standard(module) => module.source().to_owned(),
            ModuleId::Taro(library) => library.source().to_owned(),
            ModuleId::Inline(language) => files
                .inline
                .as_ref()
                .filter(|source| source.language == *language)
                .ok_or("inline source unavailable")?
                .text
                .clone(),
        };
        let shebang_end = original
            .starts_with("#!")
            .then(|| original.find(['\r', '\n']).unwrap_or(original.len()));
        let extension = path.extension().and_then(|s| s.to_str());
        let script = match extension {
            Some("luau") if shebang_end.is_some() || matches!(id, ModuleId::Inline(_)) => {
                Some(ScriptStyle::PrintResult)
            }
            Some("luau")
                if original
                    .lines()
                    .map(str::trim)
                    .find(|line| !line.is_empty() && !line.starts_with("--!"))
                    == Some("-- fino: script") =>
            {
                Some(ScriptStyle::ExplicitOutput)
            }
            // The last form of a Taro file is its value, whether or not the
            // author means to show it.
            Some("taro") if shebang_end.is_some() => Some(ScriptStyle::ExplicitOutput),
            _ => None,
        };
        if !extension.is_some_and(|extension| EXTENSIONS.contains(&extension)) {
            return Err(format!(
                "{}: expected a .luau, .lua or .taro file",
                path.display()
            ));
        }
        #[cfg(feature = "lua-conversion")]
        let converted = (extension == Some("lua"))
            .then(|| fino_convert::marked_dialect(&original))
            .flatten()
            .map(|dialect| convert_for_loading(path, &original, dialect))
            .transpose()?;
        #[cfg(not(feature = "lua-conversion"))]
        if extension == Some("lua") && has_lua_dialect_marker(&original[shebang_end.unwrap_or(0)..])
        {
            return Err(format!(
                "{}: Lua conversion requires a build with --features lua-conversion",
                path.display()
            ));
        }
        #[cfg(feature = "lua-conversion")]
        let shebang_end = shebang_end.filter(|_| converted.is_none());
        if let Some(end) = shebang_end {
            // Keep the physical line number for checker and runtime diagnostics.
            original.drain(..end);
        }
        let library = match id {
            ModuleId::Taro(library) => Some(*library),
            _ => None,
        };
        let taro = (extension == Some("taro"))
            .then(|| taro::compile(library, path, &original))
            .transpose()?;
        Ok(Self {
            original,
            script,
            taro,
            #[cfg(feature = "lua-conversion")]
            converted,
        })
    }

    /// Report a problem at a span of [`Self::luau`].
    pub fn diagnostic(&self, path: &Path, span: Range<usize>, message: &str) -> String {
        source_diagnostic(path, &self.original, self.original_span(span), message)
            .unwrap_or_else(|| format!("{}: {message}", path.display()))
    }

    pub fn luau(&self) -> &str {
        #[cfg(feature = "lua-conversion")]
        if let Some(converted) = &self.converted {
            return &converted.luau;
        }
        if let Some(taro) = &self.taro {
            return &taro.luau;
        }
        &self.original
    }

    /// The place in `original` that an offset in [`Self::luau`] stands for.
    /// Conversion from Lua can add text, which moves what follows it. The Luau
    /// of a Taro file is another text altogether.
    pub fn original_offset(&self, offset: usize) -> usize {
        #[cfg(feature = "lua-conversion")]
        if let Some(converted) = &self.converted {
            return converted.source_offset(offset);
        }
        if let Some(taro) = &self.taro {
            return taro.source_offset(offset);
        }
        offset
    }

    pub fn original_span(&self, span: Range<usize>) -> Range<usize> {
        self.original_offset(span.start)..self.original_offset(span.end)
    }

    /// The line of the Taro file for each line of [`Self::luau`]. Empty when the
    /// lines are the same.
    pub fn taro_lines(&self) -> Vec<i32> {
        self.taro
            .as_ref()
            .map_or_else(Vec::new, taro::Compiled::lines)
    }

    pub fn is_script(&self) -> bool {
        self.script.is_some()
    }

    pub fn prints_result(&self) -> bool {
        matches!(self.script, Some(ScriptStyle::PrintResult))
    }

    fn function(&self, lua: &Lua, id: &ModuleId, files: &SourceFiles) -> mlua::Result<Function> {
        let path = id.as_ref();
        let chunk_name = format!("@{}", path.display());
        let taro_lines = self.taro_lines();
        let environment = module_environment(lua, id, files)?;
        let prebuilt = match id {
            ModuleId::Standard(module) => stdlib::prebuilt(lua, *module, self.luau()),
            ModuleId::Taro(library) if stdlib::uses_prebuilt(lua) => library.bytecode(),
            _ => None,
        };
        let function = stdlib::load_prebuilt(prebuilt, self.luau(), |code, mode: ChunkMode| {
            let chunk = lua.load(code).set_mode(mode).set_name(&chunk_name);
            load_chunk(lua, chunk, &environment)
        })
        .map_err(|error| taro::load_error(error, &chunk_name[1..], &taro_lines))?;
        taro::remap(lua, &function, &taro_lines)?;
        // A Taro function has the line of its form, so look it up there.
        let text = match self.taro {
            Some(_) => &self.original,
            None => self.luau(),
        };
        introspection::remember(lua, &environment, &chunk_name, text)?;
        if let ModuleId::File(path) = id {
            // Release the app data borrow before invoking caller code.
            let hook = lua
                .app_data_ref::<FileChunkObserver>()
                .and_then(|observer| observer.0.clone());
            if let Some(hook) = hook {
                hook(lua, path, &function)?;
            }
        }
        Ok(function)
    }
}

#[cfg(not(feature = "lua-conversion"))]
fn has_lua_dialect_marker(source: &str) -> bool {
    let line = source.trim_start().split(['\r', '\n']).next();
    matches!(
        line.map(str::trim_end),
        Some("-- fino: lua51" | "-- fino: lua54")
    )
}

#[cfg(feature = "lua-conversion")]
fn convert_for_loading(
    path: &Path,
    source: &str,
    dialect: fino_convert::Dialect,
) -> Result<fino_convert::ConvertedModule, String> {
    fino_convert::convert_module(&path.to_string_lossy(), source, dialect).map_err(|error| {
        source_diagnostic(path, source, error.span, &error.message)
            .unwrap_or_else(|| format!("{}: {}", path.display(), error.message))
    })
}

pub(crate) fn source_diagnostic(
    path: &Path,
    source: &str,
    original: Range<usize>,
    message: &str,
) -> Option<String> {
    let (line, column) = source_position(source, original.start)?;
    let before = source.get(..original.start)?;
    let prefix = before.rsplit('\n').next()?;
    let source_line = source[original.start - prefix.len()..].split('\n').next()?;
    let token = source.get(original)?.split('\n').next()?;
    let padding: String = prefix
        .chars()
        .map(|c| if c == '\t' { '\t' } else { ' ' })
        .collect();
    let underline = "^".repeat(token.chars().count().max(1));
    Some(format!(
        "{}:{line}:{column}: {message}\n{source_line}\n{padding}{underline}",
        path.display()
    ))
}

pub(crate) fn source_position(source: &str, offset: usize) -> Option<(usize, usize)> {
    let before = source.get(..offset)?;
    let line = before.bytes().filter(|&b| b == b'\n').count() + 1;
    let column = before.rsplit('\n').next()?.chars().count() + 1;
    Some((line, column))
}

// A check or bundle owns the source snapshots in its import graph.
type Snapshots = HashMap<ModuleId, Arc<ModuleSource>>;

#[derive(Clone, Default)]
pub(crate) struct SourceFiles {
    namespaces: crate::Namespaces,
    snapshots: Option<Arc<Mutex<Snapshots>>>,
    candidates: Option<Arc<Mutex<BTreeSet<PathBuf>>>>,
    inline: Option<Arc<InlineSource>>,
    dependencies: Option<Arc<Dependencies>>,
}

struct InlineSource {
    language: InlineLanguage,
    anchor: PathBuf,
    text: String,
}

impl SourceFiles {
    pub fn for_vm(lua: &Lua, entry: &Path) -> mlua::Result<Self> {
        Self::default()
            .with_namespaces(crate::Namespaces::for_vm(lua))
            .with_entry(entry)
            .map_err(Error::runtime)
    }

    pub fn with_entry(mut self, entry: &Path) -> Result<Self, String> {
        self.dependencies = Dependencies::discover(entry)?.map(Arc::new);
        Ok(self)
    }

    pub fn with_namespaces(mut self, namespaces: crate::Namespaces) -> Self {
        self.namespaces = namespaces;
        self
    }

    pub fn recording() -> Self {
        Self {
            snapshots: Some(Arc::default()),
            ..Self::default()
        }
    }

    pub fn for_inline(language: InlineLanguage, text: &str) -> Result<Self, String> {
        let name = language.path();
        let directory = std::env::current_dir().map_err(|e| format!("{}: {e}", name.display()))?;
        let anchor = directory.join(name);
        let mut sources = Self::recording().with_entry(&anchor)?;
        sources.inline = Some(Arc::new(InlineSource {
            language,
            anchor,
            text: text.to_owned(),
        }));
        Ok(sources)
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
        if let Some(dependencies) = &self.dependencies {
            paths.insert(dependencies.path.clone());
        }
        if let Some(snapshots) = &self.snapshots {
            for (id, source) in snapshots.lock().unwrap().iter() {
                if let ModuleId::File(path) = id {
                    paths.insert(path.clone());
                }
                let macros = source.taro.iter().flat_map(|taro| &taro.macros);
                paths.extend(macros.cloned());
            }
        }
        paths.into_iter().collect()
    }

    pub fn resolve(&self, importer: &ModuleId, spec: &str) -> Result<ModuleId, String> {
        let standard = stdlib::Module::named(spec).filter(|module| !module.hidden_from(importer));
        if let Some(module) = standard {
            if let Some(namespace) = module.namespace() {
                self.namespaces
                    .require(namespace, self.candidates.is_some())?;
            }
            return Ok(ModuleId::Standard(module));
        }
        if stdlib::is_standard_path(spec) {
            return Err(stdlib::unknown_module(spec));
        }
        if taro::is_library_path(spec) {
            return taro::LibraryId::named(spec)
                .map(ModuleId::Taro)
                .ok_or_else(|| taro::unknown_library(spec));
        }
        if matches!(importer, ModuleId::Standard(_)) {
            return Err(format!("unknown standard-library dependency {spec:?}"));
        }
        if let Some(dependencies) = &self.dependencies
            && let Some(target) = dependencies.target(spec)
        {
            let manifest = &dependencies.path;
            let resolved = match target {
                Target::Alias(alias) => match stdlib::Module::named(alias) {
                    Some(_) => self.resolve(importer, alias),
                    None => self.resolve_relative(manifest, alias),
                },
                Target::Package(root) => {
                    let anchor = manifest
                        .parent()
                        .expect("manifest directory")
                        .join(root)
                        .join("entry.lua");
                    self.resolve_relative(&anchor, &format!("./{}", spec.replace('.', "/")))
                }
            };
            return resolved.map_err(|error| format!("dependency {spec:?}: {error}"));
        }
        self.resolve_relative(importer.as_ref(), spec)
    }

    fn declares(&self, spec: &str) -> bool {
        self.dependencies
            .as_ref()
            .is_some_and(|dependencies| dependencies.target(spec).is_some())
    }

    pub fn is_untyped_lua(&self, id: &ModuleId) -> bool {
        let ModuleId::File(path) = id else {
            return false;
        };
        path.extension().is_some_and(|ext| ext == "lua")
            && self
                .dependencies
                .as_ref()
                .is_some_and(|deps| deps.untyped(path))
    }

    fn cache_key(&self, id: &ModuleId) -> CacheKey {
        CacheKey {
            module: id.clone(),
            project: match id {
                ModuleId::File(_) => self.dependencies.as_ref().map(|deps| deps.path.clone()),
                ModuleId::Inline(_) | ModuleId::Standard(_) | ModuleId::Taro(_) => None,
            },
        }
    }

    fn inline_at(&self, path: &Path) -> Option<&InlineSource> {
        self.inline
            .as_ref()
            .filter(|source| path == source.language.path())
            .map(AsRef::as_ref)
    }

    pub fn resolve_relative(&self, importer: &Path, spec: &str) -> Result<ModuleId, String> {
        let importer = self
            .inline_at(importer)
            .map_or(importer, |source| source.anchor.as_path());
        resolve_recording(importer, spec, self.candidates.as_deref()).map(ModuleId::File)
    }

    pub fn read(&self, id: &ModuleId) -> Result<Arc<ModuleSource>, String> {
        if let Some(snapshots) = &self.snapshots
            && let Some(source) = snapshots.lock().unwrap().get(id)
        {
            return Ok(source.clone());
        }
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

#[derive(Clone, Debug, Hash, Eq, PartialEq)]
struct CacheKey {
    module: ModuleId,
    project: Option<PathBuf>,
}

impl AsRef<Path> for CacheKey {
    fn as_ref(&self) -> &Path {
        self.module.as_ref()
    }
}

#[derive(Default)]
struct ModuleCache {
    values: HashMap<CacheKey, Value>,
    active: Vec<CacheKey>,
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

/// The export of a shipped module that this VM has loaded.
pub(crate) fn loaded(lua: &Lua, id: &ModuleId) -> mlua::Result<Option<Value>> {
    let key = SourceFiles::default().cache_key(id);
    let cache = ModuleCache::for_vm(lua)?;
    let value = cache.borrow::<ModuleCache>()?.values.get(&key).cloned();
    Ok(value)
}

pub(crate) fn eval_file(lua: &Lua, path: &Path) -> mlua::Result<Value> {
    let id = ModuleId::file(path).map_err(Error::runtime)?;
    let files = SourceFiles::for_vm(lua, id.as_ref())?;
    eval_with_sources(lua, &id, &files)
}

pub(crate) fn load_inline(
    lua: &Lua,
    language: InlineLanguage,
    text: &str,
) -> mlua::Result<Function> {
    let files = SourceFiles::for_inline(language, text)
        .map_err(Error::runtime)?
        .with_namespaces(crate::Namespaces::for_vm(lua));
    let id = ModuleId::Inline(language);
    let source = files.read(&id);
    crate::InterruptHandle::check_active()?;
    source.map_err(Error::runtime)?.function(lua, &id, &files)
}

/// Whether the runner can give the chunk of an entry file `ctx` and `argv`.
pub(crate) fn takes_arguments(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "luau" || extension == "taro")
}

fn is_taro(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "taro")
}

/// What the file at `path` exports after it ran as a script. The last form of
/// a Taro file is its value, and in a script that is seldom meant as exports.
/// Only a table with a `main` function counts.
pub(crate) fn exports_of_run(path: &Path, mut values: MultiValue) -> mlua::Result<Value> {
    if is_taro(path) {
        let value = values.pop_front().unwrap_or(Value::Nil);
        let has_main = |exports: &Table| matches!(exports.raw_get("main"), Ok(Value::Function(_)));
        return Ok(match value.as_table().is_some_and(has_main) {
            true => value,
            false => Value::Nil,
        });
    }
    single_export(path, values)
}

fn single_export(path: &Path, mut values: MultiValue) -> mlua::Result<Value> {
    if values.len() > 1 {
        return Err(Error::runtime(format!(
            "{}: module must return a single export",
            path.display()
        )));
    }
    Ok(values.pop_front().unwrap_or(Value::Nil))
}

/// Load an entry file. With `run_args`, the runner is about to run this file:
/// an unmarked Luau or Taro chunk runs with them as its `...`, whatever is cached, and
/// its result stays out of the cache. A later `require` gets the module that
/// earlier ones got, or a new one. Without `run_args`, or with a `.lua` file,
/// the file is a module like any other, and its chunk gets nothing.
pub(crate) fn prepare_entry(
    lua: &Lua,
    path: &Path,
    run_args: Option<MultiValue>,
) -> mlua::Result<PreparedEntry> {
    let id = ModuleId::file(path).map_err(Error::runtime)?;
    let files = SourceFiles::for_vm(lua, id.as_ref())?;
    let key = files.cache_key(&id);
    let mut entry_source = None;
    let mut run_args = run_args;
    let luau = takes_arguments(id.as_ref());
    if luau {
        let cache = ModuleCache::for_vm(lua)?;
        {
            let state = cache.borrow::<ModuleCache>()?;
            if run_args.is_none()
                && let Some(module) = state.values.get(&key)
            {
                return Ok(PreparedEntry::Export {
                    value: module.clone(),
                    luau,
                });
            }
            if let Some(error) = cycle(&state.active, &key) {
                return Err(Error::runtime(error));
            }
        }
        let source = files.read(&id);
        crate::InterruptHandle::check_active()?;
        let source = source.map_err(Error::runtime)?;
        if source.is_script() {
            return Ok(PreparedEntry::Script {
                function: source.function(lua, &id, &files)?,
                print_result: source.prints_result(),
            });
        }
        entry_source = Some(source);
    } else {
        run_args = None;
    }
    let value = eval_module(lua, &id, &files, entry_source, run_args)?;
    Ok(PreparedEntry::Export { value, luau })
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
    eval_module(lua, id, files, None, None)
}

/// With `run_args` the chunk runs as a script, so the cache is not used.
fn eval_module(
    lua: &Lua,
    id: &ModuleId,
    files: &SourceFiles,
    entry_source: Option<Arc<ModuleSource>>,
    run_args: Option<MultiValue>,
) -> mlua::Result<Value> {
    let path = id.as_ref();
    let key = files.cache_key(id);
    let cache = ModuleCache::for_vm(lua)?;
    {
        let mut state = cache.borrow_mut::<ModuleCache>()?;
        if run_args.is_none()
            && let Some(value) = state.values.get(&key)
        {
            return Ok(value.clone());
        }
        if let Some(error) = cycle(&state.active, &key) {
            return Err(Error::runtime(error));
        }
        state.active.push(key.clone());
    }
    let _loading = Loading(&cache);
    let is_run = run_args.is_some();
    let source = entry_source.map_or_else(|| files.read(id), Ok);
    crate::InterruptHandle::check_active()?;
    let source = source.map_err(Error::runtime)?;
    let export = if let Some(native) = id.native() {
        Value::Table(native.initialize(lua)?)
    } else {
        if source.is_script() {
            return Err(Error::runtime(script_import_error(path)));
        }
        let function = {
            let _interpreted = matches!(id, ModuleId::Standard(_) | ModuleId::Taro(_))
                .then(|| stdlib::interpreting(lua, source.luau()))
                .flatten();
            source.function(lua, id, files)?
        };
        match run_args {
            Some(args) => exports_of_run(path, crate::call(lua, &function, args)?)?,
            None => single_export(path, function.call(())?)?,
        }
    };
    if !is_run {
        cache
            .borrow_mut::<ModuleCache>()?
            .values
            .insert(key, export.clone());
    }
    Ok(export)
}

/// Give each chunk its own bindings and a require relative to the entry file.
pub(crate) fn environment(lua: &Lua, canonical: &Path, files: &SourceFiles) -> mlua::Result<Table> {
    module_environment(lua, &ModuleId::File(canonical.to_owned()), files)
}

fn module_environment(lua: &Lua, id: &ModuleId, files: &SourceFiles) -> mlua::Result<Table> {
    let importer = id.clone();
    let files = files.clone();
    let require = lua.create_function(move |lua, spec: String| {
        let known = taro::LibraryId::named(&spec).is_some()
            || stdlib::Module::named(&spec).is_some_and(|module| !module.hidden_from(&importer));
        if spec.starts_with('@') && !known {
            let result = lua
                .globals()
                .get::<Function>("require")
                .and_then(|host_require| host_require.call::<Value>(spec.as_str()));
            if stdlib::is_standard_path(&spec) {
                // The host may supply its own module or fail inside its initializer.
                return result.map_err(|cause| Error::WithContext {
                    context: format!("{} in Fino's registry", stdlib::unknown_module(&spec)),
                    cause: cause.into(),
                });
            }
            if taro::is_library_path(&spec) {
                return result.map_err(|_| {
                    let problem = taro::unknown_library(&spec);
                    Error::runtime(format!("{}: {problem}", importer.as_ref().display()))
                });
            }
            return result;
        }
        let id = files
            .resolve(&importer, &spec)
            .map_err(|e| Error::runtime(format!("{}: {e}", importer.as_ref().display())))?;
        eval_with_sources(lua, &id, &files)
    })?;
    let environment = environment_with_require(lua, require)?;
    if matches!(id, ModuleId::Standard(_)) {
        stdlib::mark_environment(lua, &environment)?;
    }
    Ok(environment)
}

pub(crate) fn environment_with_require(lua: &Lua, require: Function) -> mlua::Result<Table> {
    let env = empty_environment(lua)?;
    env.raw_set("require", require)?;
    // `load_chunk` decides whether the chunk may use Luau's builtin fast paths.
    Ok(env)
}

/// An environment of its own that reads the VM's globals.
pub(crate) fn empty_environment(lua: &Lua) -> mlua::Result<Table> {
    let env = lua.create_table()?;
    let meta = lua.create_table()?;
    meta.raw_set("__index", lua.globals())?;
    env.set_metatable(Some(meta))?;
    Ok(env)
}

const FROZEN_BUILTINS: &str = "fino::frozen_builtins";

// The global libraries and functions that Luau's compiler and VM may bind by name.
const BUILTIN_LIBRARIES: [&str; 10] = [
    "bit32",
    "buffer",
    "coroutine",
    "debug",
    "math",
    "os",
    "string",
    "table",
    "utf8",
    "vector",
];
const BUILTIN_FUNCTIONS: [&str; 23] = [
    "assert",
    "error",
    "gcinfo",
    "getfenv",
    "getmetatable",
    "ipairs",
    "newproxy",
    "next",
    "pairs",
    "pcall",
    "rawequal",
    "rawget",
    "rawlen",
    "rawset",
    "select",
    "setfenv",
    "setmetatable",
    "tonumber",
    "tostring",
    "type",
    "typeof",
    "unpack",
    "xpcall",
];

fn frozen_builtins(lua: &Lua) -> mlua::Result<Option<Table>> {
    lua.named_registry_value(FROZEN_BUILTINS)
}

/// The frozen builtins, while each of their names in the global table still
/// refers to them.
fn intact_builtins(lua: &Lua) -> mlua::Result<Option<Table>> {
    let Some(builtins) = frozen_builtins(lua)? else {
        return Ok(None);
    };
    let globals = lua.globals();
    for name in BUILTIN_LIBRARIES.into_iter().chain(BUILTIN_FUNCTIONS) {
        if globals.raw_get::<Value>(name)? != builtins.raw_get::<Value>(name)? {
            return Ok(None);
        }
    }
    Ok(Some(builtins))
}

/// Make this VM's builtin library tables read-only, so that modules loaded
/// afterwards run with Luau's builtin fast calls, constant imports and native
/// loops. The `fino` command does this for the VMs it creates.
///
/// From then on, assigning to a field of a builtin library such as
/// `math.floor`, or of the metatable that strings share, raises Luau's
/// read-only table error. The global table itself
/// is left as it is: it keeps its builtins, its metatable and its other
/// globals, and all of them stay readable and writable through `_G` and
/// `Lua::globals`. A module can still assign any global name in its own
/// environment, and replacing `print`, `require` or a host global keeps
/// taking effect.
///
/// A module is compiled against the builtins as they are when it loads.
/// Assigning a builtin's name in the global table afterwards, as in
/// `_G.math = t`, changes what `_G.math` and run-time lookups find, while
/// that module's own `math` stays the builtin. A module that loads while
/// such a name is replaced looks every builtin up at run time, and so sees
/// the replacement.
///
/// Call this before the host puts anything else under a builtin's name. A
/// replacement that is already there when the builtins are frozen is taken
/// for the builtin, while Luau's fast calls run the original.
///
/// A metatable the host gave a library stays in place. If its `__index`
/// supplies a member, a module reads that member once, when it loads, and
/// keeps the value. Change such a member before the modules that use it load.
///
/// Modules in a VM that is in mlua's sandbox mode keep looking builtins up
/// as they run.
///
/// Without this call a VM keeps fully dynamic builtins at their slower speed.
pub fn freeze_builtins(lua: &Lua) -> mlua::Result<()> {
    if frozen_builtins(lua)?.is_some() {
        return Ok(());
    }
    let globals = lua.globals();
    let builtins = lua.create_table()?;
    for name in BUILTIN_LIBRARIES {
        if let Value::Table(library) = globals.raw_get(name)? {
            library.set_readonly(true);
            builtins.raw_set(name, library)?;
        }
    }
    for name in BUILTIN_FUNCTIONS {
        if let Value::Function(function) = globals.raw_get(name)? {
            builtins.raw_set(name, function)?;
        }
    }
    // Strings reach their methods through this metatable.
    if let Some(strings) = lua.type_metatable::<mlua::LuaString>() {
        strings.set_readonly(true);
    }
    builtins.set_readonly(true);
    // Lets the loader bind imports to this table. See `load_chunk`.
    builtins.set_safeenv(true);
    lua.set_named_registry_value(FROZEN_BUILTINS, builtins)
}

/// Put the frozen builtins back under their names in the global table, where
/// a script has assigned or removed one. Modules that load afterwards run on
/// Luau's fast paths again.
///
/// A host that runs separate requests in one VM can call this between them,
/// so that one request cannot replace a builtin for the next. It does nothing
/// in a VM whose builtins are not frozen.
pub fn restore_builtins(lua: &Lua) -> mlua::Result<()> {
    let Some(builtins) = frozen_builtins(lua)? else {
        return Ok(());
    };
    let globals = lua.globals();
    let readonly = globals.is_readonly();
    for name in BUILTIN_LIBRARIES.into_iter().chain(BUILTIN_FUNCTIONS) {
        let builtin: Value = builtins.raw_get(name)?;
        if globals.raw_get::<Value>(name)? != builtin {
            // A script may have frozen the global table after its change.
            globals.set_readonly(false);
            globals.raw_set(name, builtin)?;
        }
    }
    globals.set_readonly(readonly);
    Ok(())
}

/// Compile a chunk that will run in a module environment.
pub(crate) fn load_chunk(
    lua: &Lua,
    chunk: mlua::chunk::Chunk<'_>,
    environment: &Table,
) -> mlua::Result<Function> {
    // Luau resolves a chunk's imports once, as it loads the chunk, against
    // the loading thread's global table, and only if that table is marked
    // safe. Show it the frozen builtins alone for the length of the load.
    // Those become constants, so the value a module reads for `math.floor`
    // is always the function its fast call runs. `require`, `print`, host
    // globals and script globals are not there and stay live lookups.
    //
    // Luau's builtin fast paths trust a safe environment without checking
    // what a builtin's name currently refers to. That holds for a chunk
    // bound this way. If the global table now has something else under a
    // builtin's name, or the VM is sandboxed and mlua keeps its global table
    // in place, the chunk looks every name up as it runs instead.
    let globals = lua.globals();
    let bound = match intact_builtins(lua)? {
        Some(builtins) => lua.set_globals(builtins).is_ok(),
        None => false,
    };
    environment.set_safeenv(bound);
    let function = chunk.set_environment(environment.clone()).into_function();
    if bound {
        lua.set_globals(globals)?;
    }
    function
}

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::Table;

    #[test]
    fn initializer_errors_keep_the_authored_luau_line() -> mlua::Result<()> {
        let temp = tempfile::tempdir()?;
        let native = temp.path().join("helper.luau");
        let vm = Lua::new();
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
        fs::write(dir.path().join("row.luau"), "return {words = 2}")?;
        let vm = Lua::new();
        let original: Function = vm.globals().get("require")?;
        let Value::Function(later) = eval_file(&vm, &entry)? else {
            panic!()
        };
        let row: Table = later.call(())?;
        row.set("words", 7)?;
        assert_eq!(
            row,
            eval_file(&vm, &dir.path().join("row.luau"))?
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
        let message =
            "error requiring module \"@lune/custom\": could not reset to requiring context";
        let host = vm
            .load("local message = ...; return function() error(message, 0) end")
            .call::<Function>(message)?;
        vm.globals().set("require", host)?;
        let error =
            crate::load_inline(&vm, InlineLanguage::Luau, "return require('@lune/custom')")?
                .call::<Value>(())
                .unwrap_err()
                .to_string();
        assert!(
            error.contains(&format!("runtime error: {message}")),
            "{error}"
        );
        vm.globals().set("require", Value::Nil)?;
        let missing =
            crate::load_inline(&vm, InlineLanguage::Luau, "return require('@fino/custom')")?
                .call::<Value>(())
                .unwrap_err()
                .to_string();
        assert!(
            missing.starts_with("unknown standard module \"@fino/custom\" in Fino's registry"),
            "{missing}"
        );
        assert!(
            missing.contains("error converting Lua nil to function"),
            "{missing}"
        );
        Ok(())
    }

    #[test]
    fn an_unknown_registry_name_keeps_the_host_modules_nested_error() -> mlua::Result<()> {
        let dir = tempfile::tempdir()?;
        let project = dir.path().join("project");
        let vendor = dir.path().join("vendor");
        fs::create_dir(&project)?;
        fs::create_dir(&vendor)?;
        fs::write(
            project.join(".luaurc"),
            r#"{"aliases":{"lune":"../vendor"}}"#,
        )?;
        let entry = project.join("main.luau");
        fs::write(&entry, "return require('@lune/custom')")?;
        // The outer require resolves via .luaurc. The vendor module is outside
        // the project's alias scope, so its own require of the same name fails.
        fs::write(vendor.join("custom.luau"), "return require('@lune/custom')")?;
        let error = eval_file(&Lua::new(), &entry).unwrap_err().to_string();
        assert!(
            error.contains("unknown standard module \"@lune/custom\" in Fino's registry"),
            "{error}"
        );
        assert!(error.contains("@lune is not a valid alias"), "{error}");
        assert!(
            error.replace('\\', "/").contains("/vendor/custom:1:"),
            "{error}"
        );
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
