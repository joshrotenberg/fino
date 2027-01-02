//! Compile an application's literal runtime import graph for a prebuilt runner.
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use mlua::{
    Error, Function, IntoLuaMulti, Lua, MultiValue, Table, Value,
    chunk::{ChunkMode, Compiler},
};
use serde::{Deserialize, Serialize};

use crate::{
    Entry, LoadedFile, PreparedEntry, introspection,
    modules::{self, ModuleId, SourceFiles, imports::bundle_imports},
    stdlib::{self, NativeModule},
    taro,
};

/// Versioned header followed by a little-endian manifest length, the JSON
/// manifest, and the concatenated chunks. The entry has module ID zero.
const MAGIC: &[u8; 8] = b"FINOAPP\x01";

// Records, environments and cache references all belong to the VM's garbage
// collector. A failed initializer remains retryable and nil is cacheable.
const LOADER: &str = r#"
local pack, unpack, concat = table.pack, table.unpack, table.concat
local pcall, error, tostring = pcall, error, tostring
local stack = {}
local function loadModule(module)
    if module.loaded then return module.value end
    if module.loading then
        local chain = concat(stack, " -> ", module.loading, #stack)
        error("cyclic import: " .. chain .. " -> " .. module.name, 2)
    end
    local chunk = module.chunk
    if chunk == nil then
        -- Compile a module when it is first required, as a source run does, so
        -- that it sees the builtins as they are then.
        chunk = module.load(module.environment)
        module.chunk, module.load, module.environment = chunk, nil, nil
    end
    stack[#stack + 1] = module.name
    module.loading = #stack
    local results = pack(pcall(chunk))
    stack[#stack] = nil
    module.loading = nil
    if not results[1] then error(results[2], 0) end
    if results.n > 2 then error(module.name .. ": module must return a single export", 2) end
    module.value = results[2]
    module.loaded = true
    return module.value
end

-- Run the entry as a script. A later require loads the file again, in an
-- environment of its own. An error ends the program, so it passes through with
-- its traceback.
local function runEntry(module, ...)
    local chunk = module.chunk
    module.chunk = nil
    stack[1], module.loading = module.name, 1
    local results = pack(chunk(...))
    stack[1], module.loading = nil, nil
    return unpack(results, 1, results.n)
end

local function makeRequire(imports)
    return function(spec)
        local module = imports[spec]
        if module == nil then error("module not bundled for this importer: " .. tostring(spec), 2) end
        return loadModule(module)
    end
end
return makeRequire, loadModule, runEntry
"#;

#[derive(Serialize, Deserialize)]
struct Manifest {
    bytecode_abi: Option<String>,
    loader_size: usize,
    #[serde(default)]
    entry_script: bool,
    #[serde(default)]
    print_result: bool,
    modules: Vec<Module>,
}

#[derive(Serialize, Deserialize)]
struct Module {
    name: String,
    imports: BTreeMap<String, usize>,
    size: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    native: Option<NativeModule>,
    /// Set in a bytecode payload for a module that ships with the runner. The
    /// name alone does not show it: a script can have a directory `@fino`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    shipped: bool,
    /// For a module written in Taro, the line of its file for each line of the
    /// Luau in the payload.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    taro_lines: Vec<i32>,
}

pub struct BuiltBundle {
    pub payload: Vec<u8>,
    /// Source snapshots and other resolution candidates that output must preserve.
    pub inputs: Vec<PathBuf>,
}

pub struct LoadedBundle {
    pub entry_name: String,
    pub exports: Table,
    pub environment: Table,
}

pub struct LoadedEntry {
    pub entry_name: String,
    pub entry: Entry,
    pub environment: Table,
    pub print_result: bool,
}

struct ParsedEntry {
    name: String,
    entry: PreparedEntry,
    require: Function,
}

impl ParsedEntry {
    fn into_loaded(self, lua: &Lua) -> mlua::Result<LoadedEntry> {
        let file = self.entry.into_file(Path::new(&self.name))?;
        Ok(LoadedEntry {
            entry_name: self.name,
            entry: file.entry,
            environment: modules::environment_with_require(lua, self.require)?,
            print_result: file.print_result,
        })
    }
}

/// A portable source payload. Loading executes its Luau initializers in the
/// supplied VM, under the same trust and capability model as a source file.
pub struct SourceBundle<'a> {
    manifest: Manifest,
    chunks: &'a [u8],
}

impl<'a> SourceBundle<'a> {
    pub fn parse(payload: &'a [u8]) -> mlua::Result<Self> {
        let (manifest, chunks) = split_payload(payload)?;
        if manifest.bytecode_abi.is_some() || manifest.loader_size != 0 {
            return Err(Error::runtime("expected a source-only Fino bundle"));
        }
        let length = manifest
            .modules
            .iter()
            .try_fold(0usize, |total, module| total.checked_add(module.size));
        if manifest.modules.is_empty() || length != Some(chunks.len()) {
            return Err(Error::runtime("invalid Fino source bundle length"));
        }
        Ok(Self { manifest, chunks })
    }

    pub fn module_names(&self) -> impl Iterator<Item = &str> {
        self.manifest
            .modules
            .iter()
            .map(|module| module.name.as_str())
    }

    pub fn load_module(self, lua: &Lua) -> mlua::Result<LoadedBundle> {
        if self.manifest.entry_script {
            return Err(Error::runtime(
                "expected a module entry in the Fino source bundle",
            ));
        }
        loaded_module(load_parsed(lua, self.manifest, self.chunks, None)?.into_loaded(lua)?)
    }
}

struct Collector {
    files: SourceFiles,
    compiler: Compiler,
    root: PathBuf,
    ids: HashMap<ModuleId, usize>,
    manifest: Manifest,
    chunks: Vec<u8>,
}

fn module_name(root: &Path, path: &Path) -> String {
    // Use a path relative to the entry's directory, including for ../ imports.
    let mut name = PathBuf::new();
    for ancestor in root.ancestors() {
        if let Ok(tail) = path.strip_prefix(ancestor) {
            return name.join(tail).to_string_lossy().into_owned();
        }
        name.push("..");
    }
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

impl Collector {
    fn add(&mut self, module_id: &ModuleId) -> Result<usize, String> {
        let path = module_id.as_ref();
        let source = self.files.read(module_id)?;
        if source.is_script() {
            if !self.manifest.modules.is_empty() {
                return Err(modules::script_import_error(path));
            }
            self.manifest.entry_script = true;
            self.manifest.print_result = source.prints_result();
        }
        if let Some(id) = self.ids.get(module_id) {
            return Ok(*id);
        }
        let id = self.manifest.modules.len();
        let native = module_id.native();
        let luau = source.luau();
        let bytecode;
        let bytes = if native.is_some() {
            &[][..]
        } else {
            // Validate source with the runtime compiler before scanning imports.
            bytecode = self.compiler.compile(luau).map_err(|error| match error {
                Error::SyntaxError { message, .. } => {
                    let path = path.display().to_string();
                    let message = format!("{path}:{message}");
                    taro::with_taro_line(message, &path, &source.taro_lines())
                }
                _ => format!("{}: {error}", path.display()),
            })?;
            if self.manifest.bytecode_abi.is_some() {
                bytecode.as_slice()
            } else {
                luau.as_bytes()
            }
        };
        // A cycle among literal paths is legal when one require is deferred
        // inside a function. Only an actual cycle of initializers is an error.
        self.ids.insert(module_id.clone(), id);
        self.chunks.extend_from_slice(bytes);
        self.manifest.modules.push(Module {
            name: match module_id {
                ModuleId::File(path) => module_name(&self.root, path),
                ModuleId::Standard(module) => module.path().to_owned(),
                ModuleId::Taro(library) => library.path().to_owned(),
                ModuleId::Inline(_) => return Err("a bundle requires source files".to_owned()),
            },
            imports: BTreeMap::new(),
            size: bytes.len(),
            native,
            shipped: self.manifest.bytecode_abi.is_some()
                && native.is_none()
                && matches!(module_id, ModuleId::Standard(_) | ModuleId::Taro(_)),
            taro_lines: source.taro_lines(),
        });
        if native.is_some() {
            return Ok(id);
        }
        let diagnostic = |(span, message): (_, String)| source.diagnostic(path, span, &message);
        let sites = bundle_imports(luau, &self.files).map_err(diagnostic)?;
        for site in sites {
            let site = site.map_err(diagnostic)?;
            let child = self
                .files
                .resolve(module_id, &site.spec)
                .map_err(|error| source.diagnostic(path, site.literal, &error))?;
            let child_id = self.add(&child)?;
            self.manifest.modules[id]
                .imports
                .insert(site.spec, child_id);
        }
        Ok(id)
    }
}

/// Expand and compile the entry and all of its statically imported runtime
/// modules. Macros and their private helpers run only in the build phase.
///
/// With `bytecode`, the payload holds no source text. It keeps string constants,
/// line numbers and the names of modules, functions and fields, so errors and
/// tracebacks still name the file and line. A [`Repl`](crate::Repl) reports
/// that `:source` has none.
pub fn build(entry: &Path, bytecode: bool) -> Result<BuiltBundle, String> {
    build_with_namespaces(entry, bytecode, crate::Namespaces::default())
}

/// Build for a target that supplies the given optional namespaces.
pub fn build_with_namespaces(
    entry: &Path,
    bytecode: bool,
    namespaces: crate::Namespaces,
) -> Result<BuiltBundle, String> {
    let entry = entry
        .canonicalize()
        .map_err(|e| format!("{}: {e}", entry.display()))?;
    let compiler = Compiler::new().set_type_info_level(1);
    let chunks = if bytecode {
        compiler.compile(LOADER).map_err(|e| e.to_string())?
    } else {
        Vec::new()
    };
    let mut collector = Collector {
        files: SourceFiles::for_bundle()
            .with_namespaces(namespaces)
            .with_entry(&entry)?,
        compiler,
        root: entry.parent().unwrap_or(Path::new(".")).to_owned(),
        ids: HashMap::new(),
        manifest: Manifest {
            bytecode_abi: bytecode.then(|| env!("FINO_BYTECODE_ABI").to_owned()),
            loader_size: chunks.len(),
            entry_script: false,
            print_result: false,
            modules: Vec::new(),
        },
        chunks,
    };
    collector.add(&ModuleId::File(entry))?;
    let payload = encode_payload(&collector.manifest, &collector.chunks)?;
    Ok(BuiltBundle {
        payload,
        inputs: collector.files.protected_inputs(),
    })
}

/// Package an already converted, pre-resolved graph as a source-only payload.
/// The caller retains the graph's per-module source maps. The payload can be
/// loaded by [`SourceBundle`] in a build without the conversion feature.
#[cfg(feature = "lua-conversion")]
pub fn pack_lua_graph(graph: &crate::lua_conversion::ConvertedGraph) -> Result<Vec<u8>, String> {
    let mut chunks = Vec::new();
    let modules = graph
        .modules()
        .iter()
        .map(|module| {
            let luau = module.converted.luau.as_bytes();
            chunks.extend_from_slice(luau);
            Module {
                name: module.converted.source_map.path.clone(),
                imports: module.imports.clone(),
                size: luau.len(),
                native: None,
                shipped: false,
                taro_lines: Vec::new(),
            }
        })
        .collect();
    let manifest = Manifest {
        bytecode_abi: None,
        loader_size: 0,
        entry_script: false,
        print_result: false,
        modules,
    };
    encode_payload(&manifest, &chunks)
}

fn encode_payload(manifest: &Manifest, chunks: &[u8]) -> Result<Vec<u8>, String> {
    let manifest = serde_json::to_vec(manifest).map_err(|e| e.to_string())?;
    let mut payload = Vec::new();
    payload.extend_from_slice(MAGIC);
    payload.extend_from_slice(&(manifest.len() as u64).to_le_bytes());
    payload.extend_from_slice(&manifest);
    payload.extend_from_slice(chunks);
    Ok(payload)
}

fn take<'a>(cursor: &mut &'a [u8], count: usize) -> mlua::Result<&'a [u8]> {
    let (part, rest) = cursor
        .split_at_checked(count)
        .ok_or_else(|| Error::runtime("truncated Fino bundle"))?;
    *cursor = rest;
    Ok(part)
}

fn loader_chunk<'a>(abi: Option<&str>, loader: &'a [u8]) -> mlua::Result<(ChunkMode, &'a [u8])> {
    match abi {
        Some(env!("FINO_BYTECODE_ABI")) => Ok((ChunkMode::Binary, loader)),
        Some(_) => Err(Error::runtime(
            "bundled bytecode is incompatible with this runner",
        )),
        None if loader.is_empty() => Ok((ChunkMode::Text, LOADER.as_bytes())),
        None => Err(Error::runtime("unexpected loader in source bundle")),
    }
}

/// Load a bundle in memory and return the entry's exports and import context.
///
/// # Safety
///
/// The bytes must be the unmodified payload created by this runner's
/// `build`, obtained from a trusted executable image. Embedded Luau bytecode
/// is executable code and must never be accepted from untrusted input.
pub unsafe fn load(lua: &Lua, payload: &[u8]) -> mlua::Result<LoadedBundle> {
    // SAFETY: This function has the same trust requirement as load_entry.
    loaded_module(unsafe { load_entry(lua, payload) }?)
}

fn loaded_module(loaded: LoadedEntry) -> mlua::Result<LoadedBundle> {
    let LoadedEntry {
        entry_name,
        entry,
        environment,
        ..
    } = loaded;
    let Entry::Module(exports) = entry else {
        return Err(Error::runtime(modules::script_import_error(Path::new(
            &entry_name,
        ))));
    };
    Ok(LoadedBundle {
        entry_name,
        exports,
        environment,
    })
}

/// Load a bundled module or prepare a top-level script without evaluating it.
/// Install providers for all optional namespaces in the bundle before loading.
///
/// # Safety
/// The bytes must be the unmodified payload created by this runner's
/// `build`, obtained from a trusted executable image.
pub unsafe fn load_entry(lua: &Lua, payload: &[u8]) -> mlua::Result<LoadedEntry> {
    let (manifest, bytes) = split_payload(payload)?;
    load_parsed(lua, manifest, bytes, None)?.into_loaded(lua)
}

/// Load a direct CLI entry from a standalone bundle. An unmarked Luau chunk
/// runs here with `ctx` and `argv` as its `...`. A missing entry means that it
/// returned nil.
///
/// # Safety
/// The bytes must be the unmodified payload created by this runner's
/// `build`, obtained from a trusted executable image.
#[doc(hidden)]
pub unsafe fn load_entry_for_run(
    lua: &Lua,
    payload: &[u8],
    ctx: &Table,
    argv: &Table,
) -> mlua::Result<(String, Option<LoadedFile>, Table)> {
    let (manifest, bytes) = split_payload(payload)?;
    let args = (ctx, argv).into_lua_multi(lua)?;
    let parsed = load_parsed(lua, manifest, bytes, Some(args))?;
    let entry = parsed.entry.for_run(Path::new(&parsed.name))?;
    let environment = modules::environment_with_require(lua, parsed.require)?;
    Ok((parsed.name, entry, environment))
}

fn split_payload(payload: &[u8]) -> mlua::Result<(Manifest, &[u8])> {
    let mut bytes = payload
        .strip_prefix(MAGIC)
        .ok_or_else(|| Error::runtime("unrecognized Fino bundle version"))?;
    let length = u64::from_le_bytes(take(&mut bytes, 8)?.try_into().unwrap());
    let size = usize::try_from(length).map_err(Error::external)?;
    let manifest: Manifest =
        serde_json::from_slice(take(&mut bytes, size)?).map_err(Error::external)?;
    Ok((manifest, bytes))
}

/// Compile a bundled module. `shipped` is the text of a module that ships with
/// the runner, which a VM can ask to run without native code. In a source
/// payload it is also the text in `content`, so a VM that asked for prebuilt
/// bytecode loads that of the text. `taro_lines` is the field of [`Module`].
fn load_module_chunk(
    lua: &Lua,
    content: &[u8],
    mode: ChunkMode,
    name: &str,
    environment: &Table,
    shipped: Option<&str>,
    taro_lines: &[i32],
) -> mlua::Result<Function> {
    let _interpreted = shipped.and_then(|source| stdlib::interpreting(lua, source));
    let load = |content: &[u8], mode: ChunkMode| {
        let chunk = lua.load(content).set_mode(mode).set_name(name);
        modules::load_chunk(lua, chunk, environment)
    };
    let function = match shipped.filter(|_| mode == ChunkMode::Text) {
        Some(source) => stdlib::load_prebuilt(prebuilt(lua, &name[1..], source), source, load),
        None => load(content, mode),
    }
    .map_err(|error| taro::load_error(error, &name[1..], taro_lines))?;
    taro::remap(lua, &function, taro_lines)?;
    Ok(function)
}

/// The bytecode to load for the module `name` of a source payload, where `lua`
/// asked for it and `source` is the text that the build compiled under that name.
fn prebuilt(lua: &Lua, name: &str, source: &str) -> Option<&'static [u8]> {
    match name.strip_suffix(".luau").and_then(stdlib::Module::named) {
        Some(module) => stdlib::prebuilt(lua, module, source),
        None => taro::library_bytecode(name, source).filter(|_| stdlib::uses_prebuilt(lua)),
    }
}

/// With `run_args`, an unmarked Luau entry runs with them as its `...`.
fn load_parsed(
    lua: &Lua,
    manifest: Manifest,
    mut bytes: &[u8],
    run_args: Option<MultiValue>,
) -> mlua::Result<ParsedEntry> {
    let namespaces = crate::Namespaces::for_vm(lua);
    for module in &manifest.modules {
        if let Some(namespace) = module.native.and_then(NativeModule::namespace) {
            namespaces
                .require(namespace, true)
                .map_err(Error::runtime)?;
        }
    }
    let loader = take(&mut bytes, manifest.loader_size)?;
    let (mode, support) = loader_chunk(manifest.bytecode_abi.as_deref(), loader)?;
    let support_environment = modules::empty_environment(lua)?;
    stdlib::mark_environment(lua, &support_environment)?;
    let support = {
        let _interpreted = stdlib::interpreting(lua, LOADER);
        lua.load(support)
            .set_mode(mode)
            .set_name("=Fino bundle loader")
            .set_environment(support_environment)
            .into_function()?
    };
    let (make_require, load_module, run_entry): (Function, Function, Function) = support.call(())?;

    let records: Vec<Table> = (0..manifest.modules.len())
        .map(|_| lua.create_table())
        .collect::<mlua::Result<_>>()?;
    let mut entry = None;
    for (id, module) in manifest.modules.into_iter().enumerate() {
        let imports = lua.create_table_with_capacity(0, module.imports.len())?;
        for (spec, target) in module.imports {
            let record = records
                .get(target)
                .ok_or_else(|| Error::runtime("invalid bundled import index"))?;
            imports.raw_set(spec, record)?;
        }
        let require: Function = make_require.call(imports)?;
        let content = take(&mut bytes, module.size)?;
        let record = &records[id];
        record.raw_set("name", module.name.as_str())?;
        if let Some(native) = module.native {
            if !content.is_empty() || id == 0 {
                return Err(Error::runtime("invalid native module in Fino bundle"));
            }
            let chunk = lua.create_function(move |lua, ()| native.initialize(lua))?;
            record.raw_set("chunk", chunk)?;
        } else {
            let chunk_name = format!("@{}", module.name);
            let taro_lines = module.taro_lines;
            // A source payload may come from anywhere, so its text decides
            // whether a module is a shipped one. Bytecode is trusted, and the
            // runner that made it holds the text of its shipped modules.
            let source = if mode == ChunkMode::Text {
                std::str::from_utf8(content).ok()
            } else if module.shipped {
                stdlib::shipped_source(&module.name)
            } else {
                None
            };
            let shipped = stdlib::shipped_source(&module.name).filter(|text| source == Some(*text));
            // A Taro library runs as part of the script, but like those modules
            // it loads without native code.
            let interpreted = shipped.or_else(|| {
                let in_bytecode = mode == ChunkMode::Binary && module.shipped;
                taro::library_luau(&module.name).filter(|text| in_bytecode || source == Some(*text))
            });
            let new_environment = || {
                let environment = modules::environment_with_require(lua, require.clone())?;
                if shipped.is_some() {
                    stdlib::mark_environment(lua, &environment)?;
                }
                match source {
                    // Its functions have the lines of a Taro file, which the
                    // payload does not hold.
                    _ if !taro_lines.is_empty() => {}
                    Some(source) => {
                        introspection::remember(lua, &environment, &chunk_name, source)?;
                    }
                    None if mode == ChunkMode::Binary => {
                        introspection::remember_bytecode(lua, &environment, &chunk_name)?;
                    }
                    None => {}
                }
                mlua::Result::Ok(environment)
            };
            if id == 0 {
                // The entry runs next. The loader compiles every other
                // module at its first `require`.
                let environment = new_environment()?;
                let chunk = load_module_chunk(
                    lua,
                    content,
                    mode,
                    &chunk_name,
                    &environment,
                    interpreted,
                    &taro_lines,
                )?;
                record.raw_set("chunk", chunk)?;
            }
            // An entry that runs as a script is not the module of its file.
            if id != 0 || run_args.is_some() {
                record.raw_set("environment", new_environment()?)?;
                let content = content.to_vec();
                let load = lua.create_function(move |lua, environment: Table| {
                    load_module_chunk(
                        lua,
                        &content,
                        mode,
                        &chunk_name,
                        &environment,
                        interpreted,
                        &taro_lines,
                    )
                })?;
                record.raw_set("load", load)?;
            }
        }
        if id == 0 {
            entry = Some((module.name, require));
        }
    }
    if !bytes.is_empty() {
        return Err(Error::runtime("trailing data in Fino bundle"));
    }
    let (entry_name, require) = entry.ok_or_else(|| Error::runtime("empty Fino bundle"))?;
    let entry = if manifest.entry_script {
        PreparedEntry::Script {
            function: records[0].raw_get("chunk")?,
            print_result: manifest.print_result,
        }
    } else {
        let path = Path::new(&entry_name);
        let luau = modules::takes_arguments(path);
        let value = match run_args {
            Some(mut args) if luau => {
                args.push_front(Value::Table(records[0].clone()));
                modules::exports_of_run(path, crate::call(lua, &run_entry, args)?)?
            }
            _ => load_module.call(&records[0])?,
        };
        PreparedEntry::Export { value, luau }
    };
    Ok(ParsedEntry {
        name: entry_name,
        entry,
        require,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::ffi;
    use std::fs;

    #[test]
    fn incompatible_bytecode_is_rejected_before_loading() {
        let error = loader_chunk(Some("different compiler"), b"").unwrap_err();
        assert!(error.to_string().contains("incompatible"));
    }

    #[test]
    fn portable_source_loader_rejects_bytecode_payloads() -> mlua::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("tool.luau");
        fs::write(&path, "return {number = 42}")?;
        let code = build(&path, false).unwrap();
        let source = SourceBundle::parse(&code.payload)?;
        assert_eq!(source.module_names().collect::<Vec<_>>(), ["tool.luau"]);
        let lua = Lua::new();
        let module = source.load_module(&lua)?;
        assert_eq!(module.exports.get::<i32>("number")?, 42);
        let binary = build(&path, true).unwrap();
        let error = SourceBundle::parse(&binary.payload).err().unwrap();
        assert!(error.to_string().contains("source-only"));
        Ok(())
    }

    #[test]
    fn a_saved_function_uses_its_defining_modules_source_after_relocation() -> mlua::Result<()> {
        let dir = tempfile::tempdir()?;
        let entry = dir.path().join("main.luau");
        fs::create_dir(dir.path().join("helpers"))?;
        fs::write(
            &entry,
            r#"return {later = function() return require("./helpers/main.luau").double end}"#,
        )?;
        let helper = Path::new("helpers").join("main.luau");
        let definitions = [
            "local function twice(value: number): number\n    return value * 2\nend",
            "local function twice(value: number): number\n    return value + value\nend",
        ];
        let bundle = |definition: &str, bytecode| {
            fs::write(
                dir.path().join(&helper),
                format!("{definition}\nreturn {{double = twice}}"),
            )
            .unwrap();
            build(&entry, bytecode).unwrap()
        };
        let bundles = [
            bundle(definitions[0], false),
            bundle(definitions[1], false),
            bundle(definitions[1], true),
        ];
        dir.close()?;

        let lua = Lua::new();
        let mut prompts = Vec::new();
        for built in bundles {
            // SAFETY: The matching compiler above produced this payload.
            let app = unsafe { load(&lua, &built.payload)? };
            let mut repl = crate::Repl::in_environment(
                &lua,
                app.environment,
                app.exports,
                Value::Nil,
                lua.create_table()?,
                lua.create_table()?,
            )?;
            repl.eval("saved = module.later()")?;
            prompts.push(repl);
        }
        // The bytecode bundle has no text, although a source bundle in the
        // same VM has a module with the same name.
        let mut without_source = prompts.pop().unwrap();
        let error = without_source.eval(":source saved").err().unwrap();
        assert!(
            error.to_string().contains(&format!(
                "no Luau source for 'saved' ({}:1): a --bytecode build leaves it out",
                helper.display()
            )),
            "{error}"
        );
        for (mut repl, definition) in prompts.into_iter().zip(definitions) {
            let crate::ReplInput::Display(output) = repl.eval(":source saved")? else {
                panic!("source lookup should render verbatim");
            };
            assert_eq!(output, format!("{}:1\n{definition}", helper.display()));
        }
        Ok(())
    }

    #[test]
    fn bytecode_payloads_hold_no_source_and_mark_only_shipped_modules() -> mlua::Result<()> {
        let dir = tempfile::tempdir()?;
        let entry = dir.path().join("main.luau");
        fs::create_dir(dir.path().join("@fino"))?;
        let own =
            "-- text of the script\nlocal function one(): number return 1 end\nreturn {join = one}";
        fs::write(dir.path().join("@fino").join("path.luau"), own)?;
        fs::write(
            &entry,
            "-- text of the script\n\
             return {shipped = require('@fino/path').join, own = require('./@fino/path').join}",
        )?;
        let holds = |payload: &[u8], text: &str| {
            payload
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        };
        let source = build(&entry, false).unwrap().payload;
        let bytecode = build(&entry, true).unwrap().payload;
        // The shipped text is in every runner, so the payload omits it too.
        for text in ["-- text of the script", "one(): number", "--!strict"] {
            assert!(holds(&source, text), "{text}");
            assert!(!holds(&bytecode, text), "{text}");
        }

        let lua = Lua::new();
        // SAFETY: The matching compiler above produced this payload.
        let app = unsafe { load(&lua, &bytecode)? };
        let marked: Table = lua.named_registry_value("fino::standard_environments")?;
        for (name, expected) in [("shipped", true), ("own", false)] {
            let environment = app.exports.get::<Function>(name)?.environment();
            let mark: Option<bool> = marked.raw_get(environment)?;
            assert_eq!(mark.unwrap_or(false), expected, "{name}");
        }
        Ok(())
    }

    #[test]
    fn a_source_bundle_loads_bytecode_for_the_shipped_text_alone() -> mlua::Result<()> {
        let dir = tempfile::tempdir()?;
        let entry = dir.path().join("main.luau");
        fs::create_dir(dir.path().join("@fino"))?;
        fs::write(
            dir.path().join("@fino").join("path.luau"),
            "local function own() return 'own text' end\nreturn {join = own}",
        )?;
        fs::write(
            &entry,
            r#"local array = require("@fino/array")
            local test = require("@taro/test")
            local own = require("./@fino/path")
            local function failing() error("from the callback") end
            return {
                names = function()
                    return {debug.info(array.map, "n"), debug.info(test.eq, "n"), debug.info(own.join, "n")}
                end,
                own = own.join,
                through = function() return select(2, xpcall(array.map, debug.traceback, failing, {1})) end,
                library = function() return select(2, xpcall(test.eq, debug.traceback, 1, 2, "two")) end,
            }"#,
        )?;
        let built = build(&entry, false).unwrap();
        dir.close()?;
        // A compiler without debug information gives the functions that it
        // compiles no names. Those from the build's bytecode have theirs.
        let load = |opted_in: bool, debug_level: u8| -> mlua::Result<(Lua, Table)> {
            let lua = Lua::new();
            lua.set_compiler(stdlib::standard_module_compiler().set_debug_level(debug_level));
            if opted_in {
                stdlib::use_prebuilt_standard_modules(&lua);
            }
            // SAFETY: The payload came directly from this runner's compiler.
            let exports = unsafe { super::load(&lua, &built.payload)? }.exports;
            Ok((lua, exports))
        };
        for (opted_in, expected) in [(true, ["map", "eq", ""]), (false, ["", "", ""])] {
            let (_lua, exports) = load(opted_in, 0)?;
            let names: Vec<String> = exports.get::<Function>("names")?.call(())?;
            assert_eq!(names, expected, "opted in: {opted_in}");
            let own: String = exports.get::<Function>("own")?.call(())?;
            assert_eq!(own, "own text", "opted in: {opted_in}");
        }
        // With the compiler of `fino`, both ways report the same.
        let [compiled, prebuilt] = [false, true].map(|opted_in| {
            let (_lua, exports) = load(opted_in, 1).unwrap();
            ["through", "library"].map(|name| {
                let function: Function = exports.get(name).unwrap();
                function.call::<String>(()).unwrap()
            })
        });
        assert_eq!(prebuilt, compiled);
        let [through, library] = compiled;
        assert!(through.contains("@fino/array.luau:"), "{through}");
        assert!(library.contains("@taro/test.taro:"), "{library}");
        Ok(())
    }

    /// Report whether the Luau function at a level of the call stack runs as
    /// native code. Level 1 is the caller.
    unsafe extern "C-unwind" fn native_at(state: *mut ffi::lua_State) -> std::ffi::c_int {
        unsafe {
            let level = ffi::lua_tointeger(state, 1) as std::ffi::c_int;
            ffi::lua_pushboolean(state, ffi::lua_incustomexecution(state, level));
        }
        1
    }

    fn native_probe(lua: &Lua) -> mlua::Result<Function> {
        // SAFETY: the callback uses the C ABI and pushes one boolean.
        unsafe { lua.create_c_function(native_at) }
    }

    fn native_supported() -> bool {
        #[cfg(feature = "host")]
        // SAFETY: this query of the host takes no VM pointers.
        return unsafe { ffi::luau_codegen_supported() != 0 };
        #[cfg(not(feature = "host"))]
        false
    }

    #[test]
    fn an_opted_in_vm_interprets_only_the_loader_and_the_shipped_modules() -> mlua::Result<()> {
        let dir = tempfile::tempdir()?;
        let entry = dir.path().join("main.luau");
        // A global lookup leaves native code, so each file keeps the probe in
        // a local. The second module loads while a function of the script
        // runs, after shipped modules, and loads another before the third.
        fs::write(
            &entry,
            r#"-- fino: script
            local probe = probe
            local array = require("@fino/array")
            local function own() return probe(1) end
            local function shipped() return array.map(probe, {1})[1] end
            local function later() return require("./later") end
            return {own = own(), shipped = shipped(), later = later()}"#,
        )?;
        fs::write(
            dir.path().join("later.luau"),
            r#"local probe = probe
            local sort = require("@fino/array").sort
            local path = require("@fino/path")
            local last = require("./last")
            local function own() return probe(1) end
            -- Level 1 is this function, 2 the module, 3 pcall and 4 the loader.
            local function loader()
                assert(debug.info(4, "s") == "Fino bundle loader")
                return probe(4)
            end
            return {own = own(), loader = loader(), last = last, sort = sort, join = path.join}"#,
        )?;
        fs::write(
            dir.path().join("last.luau"),
            "local probe = probe\nlocal function own() return probe(1) end\nreturn own()",
        )?;
        let bundles = [false, true].map(|bytecode| build(&entry, bytecode).unwrap());
        dir.close()?;
        for built in bundles {
            for (opted_in, enabled) in [(true, true), (false, true), (false, false)] {
                let lua = Lua::new();
                #[cfg(feature = "host")]
                lua.enable_jit(enabled);
                // As in `fino`: a builtin that a script could replace is a
                // global lookup.
                crate::freeze_builtins(&lua)?;
                if opted_in {
                    stdlib::use_prebuilt_standard_modules(&lua);
                }
                lua.globals().set("probe", native_probe(&lua)?)?;
                // SAFETY: The payload came directly from this runner's compiler.
                let app = unsafe { load_entry(&lua, &built.payload)? };
                let Entry::Script(script) = app.entry else {
                    panic!("the entry is a script");
                };
                let result: Table = script.call(())?;
                let later: Table = result.get("later")?;
                let native = enabled && native_supported();
                let case = format!("opted in: {opted_in}, enabled: {enabled}");
                assert_eq!(result.get::<bool>("own")?, native, "script, {case}");
                assert_eq!(later.get::<bool>("own")?, native, "module, {case}");
                assert_eq!(later.get::<bool>("last")?, native, "nested module, {case}");
                let shipped = native && !opted_in;
                assert_eq!(result.get::<bool>("shipped")?, shipped, "shipped, {case}");
                assert_eq!(later.get::<bool>("loader")?, shipped, "loader, {case}");
            }
        }
        Ok(())
    }

    #[test]
    fn a_shipped_module_can_ask_for_native_code_and_a_failed_load_restores_it() -> mlua::Result<()>
    {
        let lua = Lua::new();
        stdlib::use_prebuilt_standard_modules(&lua);
        let environment = modules::empty_environment(&lua)?;
        environment.set("probe", native_probe(&lua)?)?;
        let runs_native = |text: &str, shipped: bool| -> mlua::Result<bool> {
            let shipped = shipped.then_some(text);
            let bytecode = Compiler::new().compile(text)?;
            let [source, bytecode] = [
                (text.as_bytes(), ChunkMode::Text),
                (&bytecode[..], ChunkMode::Binary),
            ]
            .map(|(content, mode)| {
                load_module_chunk(
                    &lua,
                    content,
                    mode,
                    "@module.luau",
                    &environment,
                    shipped,
                    &[],
                )?
                .call::<Function>(())?
                .call::<bool>(())
            });
            let source = source?;
            assert_eq!(source, bytecode?, "{text}");
            Ok(source)
        };
        let plain = "--!strict\nlocal probe = probe\nreturn function() return probe(1) end";
        let marked =
            "--!strict\n--!native\nlocal probe = probe\nreturn function() return probe(1) end";
        assert!(!runs_native(plain, true)?);
        let function = "local probe = probe\nreturn @native function() return probe(1) end";
        assert_eq!(runs_native(function, true)?, native_supported());
        assert_eq!(runs_native(marked, true)?, native_supported());
        assert_eq!(runs_native(plain, false)?, native_supported());

        for (content, mode) in [
            (&b"return ("[..], ChunkMode::Text),
            (&b"\x01"[..], ChunkMode::Binary),
        ] {
            let failed = load_module_chunk(
                &lua,
                content,
                mode,
                "@broken.luau",
                &environment,
                Some("return ("),
                &[],
            );
            assert!(failed.is_err());
            assert_eq!(runs_native(plain, false)?, native_supported());
        }
        Ok(())
    }

    #[test]
    fn bundled_imports_are_lazy_retryable_and_keyed_by_resolved_module() -> mlua::Result<()> {
        let dir = tempfile::tempdir()?;
        let entry = dir.path().join("main.lua");
        fs::write(
            &entry,
            r#"return {test = function()
            local ok = pcall(function() return require('./row') end)
            assert(not ok)
            local row = require('./row.luau')
            row.quantity = 6
            assert(rawequal(row, require('./row')) and require('./row').quantity == 6)
            assert(require('./nothing') == nil and require('./nothing') == nil)
        end}"#,
        )?;
        fs::write(
            dir.path().join("row.luau"),
            r#"counts.row += 1
            if counts.row == 1 then error("retry") end
            return {}"#,
        )?;
        fs::write(
            dir.path().join("nothing.lua"),
            "counts.nothing += 1\nreturn nil",
        )?;
        let bundles = [false, true].map(|bytecode| build(&entry, bytecode).unwrap());
        dir.close()?;
        for built in bundles {
            let lua = Lua::new();
            let original: Function = lua.globals().get("require")?;
            let counts = lua.create_table_from([("row", 0), ("nothing", 0)])?;
            lua.globals().set("counts", &counts)?;
            // SAFETY: The payload came directly from this runner's compiler.
            let app = unsafe { load(&lua, &built.payload)? };
            assert_eq!(counts.get::<u32>("row")?, 0);
            app.exports.get::<Function>("test")?.call::<()>(())?;
            assert_eq!(counts.get::<u32>("row")?, 2);
            assert_eq!(counts.get::<u32>("nothing")?, 1);
            assert_eq!(lua.globals().get::<Function>("require")?, original);
        }
        Ok(())
    }

    #[test]
    fn bundling_rejects_unresolvable_graphs_and_accepts_local_require_bindings() {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("app.luau");
        fs::write(&entry, "local spec = \"./other\"\nreturn require(spec)").unwrap();
        let err = build(&entry, false).err().unwrap();
        assert!(
            err.contains("app.luau:2:") && err.contains("literal relative path"),
            "{err}"
        );

        let other = dir.path().join("other.luau");
        fs::write(&entry, "return require(\"./other\")").unwrap();
        fs::write(&other, "--!strict\nlocal n=2i64\nreturn require('./app')").unwrap();
        let err = build(&entry, false).err().unwrap();
        assert!(
            err.contains("other.luau:2:") && err.contains("Malformed number"),
            "{err}"
        );
        fs::write(
            &other,
            "local function localCall(require) return require('./no-file') end\nreturn {}",
        )
        .unwrap();
        let built = build(&entry, false).unwrap();
        assert!(
            built.inputs.iter().any(|path| path.ends_with("other.lua")),
            "missing alternate extension"
        );
    }

    #[test]
    fn cyclic_static_imports_check_initialization_order_at_runtime() -> mlua::Result<()> {
        let dir = tempfile::tempdir()?;
        let a = dir.path().join("a.lua");
        let b = dir.path().join("b.lua");
        fs::write(&a, "return {load = function() return require('./b') end}")?;
        fs::write(&b, "return require('./a')")?;
        for bytecode in [false, true] {
            let built = build(&a, bytecode).unwrap();
            let lua = Lua::new();
            // SAFETY: Both complete payloads in this test are created here.
            let app = unsafe { load(&lua, &built.payload)? };
            let back: Table = app.exports.get::<Function>("load")?.call(())?;
            assert_eq!(app.exports.to_pointer(), back.to_pointer());
        }
        // An eager cycle can be caught and retried after the script changes
        // the condition controlling that require.
        let entry = dir.path().join("main.lua");
        fs::write(
            entry.as_path(),
            r#"return {load = function() return require('./a') end}"#,
        )?;
        fs::write(a, "if eager then return require('./b') end return {}")?;
        for bytecode in [false, true] {
            let lua = Lua::new();
            let built = build(&entry, bytecode).unwrap();
            // SAFETY: Built with this binary immediately above.
            let app = unsafe { load(&lua, &built.payload)? };
            let get: Function = app.exports.get("load")?;
            lua.globals().set("eager", true)?;
            let error = get.call::<Table>(()).unwrap_err().to_string();
            assert!(
                error.contains("cyclic import: a.lua -> b.lua -> a.lua"),
                "{error}"
            );
            lua.globals().set("eager", false)?;
            get.call::<Table>(())?;
        }
        Ok(())
    }
}
