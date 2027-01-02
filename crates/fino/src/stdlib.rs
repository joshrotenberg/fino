//! Sources shipped with the runner and the Rust library.

use crate::{modules::ModuleId, namespaces::Namespace};

pub(crate) fn is_standard_path(spec: &str) -> bool {
    spec.starts_with("@fino/") || spec.starts_with("@lune/")
}

/// The modules that the reference documents for scripts. A Taro file can use
/// each of them by its name without a `require`.
pub(crate) const PUBLIC_MODULES: [&str; 25] = [
    "array", "base64", "cli", "csv", "env", "fs", "gzip", "hash", "host", "http", "io", "json",
    "jsonrpc", "mcp", "path", "process", "regex", "sqlite", "sse", "task", "tcp", "test", "time",
    "toml", "yaml",
];

/// The text of the shipped module that a bundle records under `path`. A bundled
/// file can have the same name, so compare its text before treating it as shipped.
pub(crate) fn shipped_source(path: &str) -> Option<&'static str> {
    path.strip_suffix(".luau")
        .and_then(Module::named)
        .filter(|module| module.native().is_none())
        .map(Module::source)
}

const ENVIRONMENTS: &str = "fino::standard_environments";

/// Record the environment of a shipped module or the bundle loader. Its
/// functions are recognized by it, because a file path can produce any chunk name.
pub(crate) fn mark_environment(lua: &mlua::Lua, environment: &mlua::Table) -> mlua::Result<()> {
    let marked = match lua.named_registry_value::<Option<mlua::Table>>(ENVIRONMENTS)? {
        Some(table) => table,
        None => {
            let table = lua.create_table()?;
            table.set_metatable(Some(lua.create_table_from([("__mode", "k")])?))?;
            lua.set_named_registry_value(ENVIRONMENTS, &table)?;
            table
        }
    };
    marked.raw_set(environment, true)
}

/// Whether the running Luau function belongs to a shipped module or the bundle loader.
/// A script can move its own function into such an environment with `setfenv`. That
/// function then goes on after an exit, but its caller stops and the status stands.
pub(crate) fn is_running(lua: &mlua::Lua) -> bool {
    let environment = lua
        .inspect_stack(0, |frame| frame.function().environment())
        .flatten();
    let marked = lua.named_registry_value::<Option<mlua::Table>>(ENVIRONMENTS);
    let (Some(environment), Ok(Some(marked))) = (environment, marked) else {
        return false;
    };
    marked.raw_get(environment).unwrap_or(false)
}

pub(crate) fn unknown_module(spec: &str) -> String {
    format!("unknown standard module {spec:?}")
}

mod compiler;

pub use compiler::standard_module_compiler;

/// Set on a VM by [`use_prebuilt_standard_modules`].
struct Prebuilt;

/// Bytecode that the build compiled from the standard modules' sources, by
/// source file name. It is empty where the build could not compile for the
/// target.
static BYTECODE: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/stdlib_bytecode.rs"));

/// Load Fino's standard modules into `lua` the way the `fino` command does,
/// from now on: from bytecode compiled when this crate was built, and without
/// native code.
///
/// Compiling a standard module from its source costs a script up to 0.5 ms
/// before it runs, and compiling that to native code costs about 2 ms more
/// for each of `@fino/fs`, `@fino/process` and `@fino/task`, although most of
/// that code only passes its arguments on to the host. A module that starts
/// with `--!native` keeps its native code. One that marks single functions
/// `@native` gets native code for those alone, which `@fino/http` does for
/// what runs at each request.
///
/// A [bundle](crate::bundle) brings its own copy of these modules. The VM treats
/// that copy the same way, and runs the bundle loader without native code.
///
/// The bytecode is what [`standard_module_compiler`] makes of the sources, so
/// tracebacks name the same chunks, functions and lines. Give the VM that
/// compiler. Leave this out for a VM whose compiler has to produce something
/// else for these modules, such as the local names a debugger reads.
///
/// Call this only on a VM that has native code generation enabled, and leave
/// it enabled: Fino turns it off around each of these loads and on again
/// afterwards, and mlua cannot say which state it was in.
pub fn use_prebuilt_standard_modules(lua: &mlua::Lua) {
    lua.set_app_data(Prebuilt);
}

/// Whether `lua` asked for the bytecode that the build compiled.
pub(crate) fn uses_prebuilt(lua: &mlua::Lua) -> bool {
    lua.app_data_ref::<Prebuilt>().is_some()
}

/// The bytecode to load in place of `source`, where `lua` asked for it and
/// `source` is the text that the build compiled for `module`.
pub(crate) fn prebuilt(lua: &mlua::Lua, module: Module, source: &str) -> Option<&'static [u8]> {
    if !uses_prebuilt(lua) {
        return None;
    }
    module.bytecode().filter(|_| source == module.source())
}

/// Load a chunk from `bytecode`, or from `source` where there is no bytecode
/// or the VM does not accept it.
///
/// Luau refuses bytecode of a version it does not read with an error. The
/// build compiles with the Luau that the VM links, so that takes a build
/// which went around the one-version check in `build.rs`.
pub(crate) fn load_prebuilt<T>(
    bytecode: Option<&[u8]>,
    source: &str,
    load: impl Fn(&[u8], mlua::chunk::ChunkMode) -> mlua::Result<T>,
) -> mlua::Result<T> {
    use mlua::chunk::ChunkMode;
    match bytecode.map(|bytecode| load(bytecode, ChunkMode::Binary)) {
        Some(Ok(loaded)) => Ok(loaded),
        _ => load(source.as_bytes(), ChunkMode::Text),
    }
}

/// Without the `host` feature Luau has no native code generation to switch.
pub(crate) fn enable_native_code(lua: &mlua::Lua, enabled: bool) {
    #[cfg(feature = "host")]
    lua.enable_jit(enabled);
    #[cfg(not(feature = "host"))]
    let _ = (lua, enabled);
}

/// Keeps native code generation off until dropped.
pub(crate) struct Interpreting<'lua>(&'lua mlua::Lua);

impl Drop for Interpreting<'_> {
    fn drop(&mut self) {
        enable_native_code(self.0, true);
    }
}

/// Start loading a standard module from `source` the way its VM asked for.
pub(crate) fn interpreting<'lua>(lua: &'lua mlua::Lua, source: &str) -> Option<Interpreting<'lua>> {
    lua.app_data_ref::<Prebuilt>()?;
    let mut directives = source.lines().take_while(|line| line.starts_with("--!"));
    if directives.any(|line| line.trim_end() == "--!native") || source.contains("@native ") {
        return None;
    }
    enable_native_code(lua, false);
    Some(Interpreting(lua))
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum Module {
    Array,
    ArraySort,
    Cli,
    ContextCheck,
    Csv,
    Fs,
    FsTypes,
    FsWalk,
    FsWatch,
    Env,
    EnvTypes,
    Host,
    Http,
    Io,
    IoTypes,
    Json,
    JsonRpc,
    LuneFs,
    LuneProcess,
    Mcp,
    Path,
    PathTypes,
    Process,
    Sse,
    SseParser,
    Sqlite,
    Task,
    TaskChannel,
    TaskCore,
    TaskTypes,
    Tcp,
    Test,
    Toml,
    Yaml,
    Regex,
    Time,
    Base64,
    Gzip,
    Hash,
    HashCore,
}

impl Module {
    pub(crate) fn named(spec: &str) -> Option<Self> {
        match spec {
            "@fino/array" => Some(Self::Array),
            "@fino/array-sort" => Some(Self::ArraySort),
            "@fino/cli" => Some(Self::Cli),
            "@fino/context-check" => Some(Self::ContextCheck),
            "@fino/csv" => Some(Self::Csv),
            "@fino/fs" => Some(Self::Fs),
            "@fino/fs-types" => Some(Self::FsTypes),
            "@fino/fs-walk" => Some(Self::FsWalk),
            "@fino/fs-watch" => Some(Self::FsWatch),
            "@fino/env" => Some(Self::Env),
            "@fino/env-types" => Some(Self::EnvTypes),
            "@fino/host" => Some(Self::Host),
            "@fino/http" => Some(Self::Http),
            "@fino/io" => Some(Self::Io),
            "@fino/io-types" => Some(Self::IoTypes),
            "@fino/json" => Some(Self::Json),
            "@fino/jsonrpc" => Some(Self::JsonRpc),
            "@lune/fs" => Some(Self::LuneFs),
            "@lune/process" => Some(Self::LuneProcess),
            "@fino/mcp" => Some(Self::Mcp),
            "@fino/path" => Some(Self::Path),
            "@fino/path-types" => Some(Self::PathTypes),
            "@fino/process" => Some(Self::Process),
            "@fino/sse" => Some(Self::Sse),
            "@fino/sse-parser" => Some(Self::SseParser),
            "@fino/sqlite" => Some(Self::Sqlite),
            "@fino/task" => Some(Self::Task),
            "@fino/task-channel" => Some(Self::TaskChannel),
            "@fino/task-core" => Some(Self::TaskCore),
            "@fino/task-types" => Some(Self::TaskTypes),
            "@fino/tcp" => Some(Self::Tcp),
            "@fino/test" => Some(Self::Test),
            "@fino/toml" => Some(Self::Toml),
            "@fino/yaml" => Some(Self::Yaml),
            "@fino/regex" => Some(Self::Regex),
            "@fino/time" => Some(Self::Time),
            "@fino/base64" => Some(Self::Base64),
            "@fino/gzip" => Some(Self::Gzip),
            "@fino/hash" => Some(Self::Hash),
            "@fino/hash-core" => Some(Self::HashCore),
            _ => None,
        }
    }

    /// Whether only the modules it belongs to may require this one. To
    /// anything else its name is unknown.
    pub(crate) fn hidden_from(self, importer: &ModuleId) -> bool {
        let task = *importer == ModuleId::Standard(Self::Task);
        match self {
            Self::TaskCore => !task && *importer != ModuleId::Standard(Self::TaskChannel),
            Self::TaskChannel => !task,
            Self::HashCore => *importer != ModuleId::Standard(Self::Hash),
            _ => false,
        }
    }

    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Array => "@fino/array.luau",
            Self::ArraySort => "@fino/array-sort.luau",
            Self::Cli => "@fino/cli.luau",
            Self::ContextCheck => "@fino/context-check.luau",
            Self::Csv => "@fino/csv.luau",
            Self::Fs => "@fino/fs.luau",
            Self::FsTypes => "@fino/fs-types.luau",
            Self::FsWalk => "@fino/fs-walk.luau",
            Self::FsWatch => "@fino/fs-watch.luau",
            Self::Env => "@fino/env.luau",
            Self::EnvTypes => "@fino/env-types.luau",
            Self::Host => "@fino/host.luau",
            Self::Http => "@fino/http.luau",
            Self::Io => "@fino/io.luau",
            Self::IoTypes => "@fino/io-types.luau",
            Self::Json => "@fino/json.luau",
            Self::JsonRpc => "@fino/jsonrpc.luau",
            Self::LuneFs => "@lune/fs.luau",
            Self::LuneProcess => "@lune/process.luau",
            Self::Mcp => "@fino/mcp.luau",
            Self::Path => "@fino/path.luau",
            Self::PathTypes => "@fino/path-types.luau",
            Self::Process => "@fino/process.luau",
            Self::Sse => "@fino/sse.luau",
            Self::SseParser => "@fino/sse-parser.luau",
            Self::Sqlite => "@fino/sqlite.luau",
            Self::Task => "@fino/task.luau",
            Self::TaskChannel => "@fino/task-channel.luau",
            Self::TaskCore => "@fino/task-core.luau",
            Self::TaskTypes => "@fino/task-types.luau",
            Self::Tcp => "@fino/tcp.luau",
            Self::Test => "@fino/test.luau",
            Self::Toml => "@fino/toml.luau",
            Self::Yaml => "@fino/yaml.luau",
            Self::Regex => "@fino/regex.luau",
            Self::Time => "@fino/time.luau",
            Self::Base64 => "@fino/base64.luau",
            Self::Gzip => "@fino/gzip.luau",
            Self::Hash => "@fino/hash.luau",
            Self::HashCore => "@fino/hash-core.luau",
        }
    }

    pub(crate) fn native(self) -> Option<NativeModule> {
        match self {
            Self::Csv => Some(NativeModule::Csv),
            Self::Host => Some(NativeModule::Host),
            Self::Json => Some(NativeModule::Json),
            Self::JsonRpc => Some(NativeModule::JsonRpc),
            Self::LuneFs => Some(NativeModule::LuneFs),
            Self::LuneProcess => Some(NativeModule::LuneProcess),
            Self::SseParser => Some(NativeModule::SseParser),
            Self::TaskCore => Some(NativeModule::TaskCore),
            Self::Toml => Some(NativeModule::Toml),
            Self::Yaml => Some(NativeModule::Yaml),
            Self::Regex => Some(NativeModule::Regex),
            Self::Time => Some(NativeModule::Time),
            Self::Base64 => Some(NativeModule::Base64),
            Self::Gzip => Some(NativeModule::Gzip),
            Self::HashCore => Some(NativeModule::Hash),
            _ => None,
        }
    }

    pub(crate) fn namespace(self) -> Option<Namespace> {
        match self {
            Self::Mcp => Some(Namespace::Mcp),
            _ => self.native().and_then(NativeModule::namespace),
        }
    }

    /// The bytecode that the build compiled from [`Self::source`].
    fn bytecode(self) -> Option<&'static [u8]> {
        // `stdlib/NAME.luau` holds `@fino/NAME`, and `stdlib/lune-NAME.luau`
        // holds `@lune/NAME`.
        let path = self.path();
        let fino = path.strip_prefix("@fino/");
        let lune = path.strip_prefix("@lune/");
        BYTECODE
            .iter()
            .find(|(file, _)| {
                fino == Some(file)
                    || lune.is_some_and(|name| file.strip_prefix("lune-") == Some(name))
            })
            .map(|(_, bytecode)| *bytecode)
    }

    pub(crate) fn source(self) -> &'static str {
        match self {
            Self::Array => include_str!("../stdlib/array.luau"),
            Self::ArraySort => include_str!("../stdlib/array-sort.luau"),
            Self::Cli => include_str!("../stdlib/cli.luau"),
            Self::ContextCheck => include_str!("../stdlib/context-check.luau"),
            Self::Csv => include_str!("../stdlib/csv.luau"),
            Self::Fs => include_str!("../stdlib/fs.luau"),
            Self::FsTypes => include_str!("../stdlib/fs-types.luau"),
            Self::FsWalk => include_str!("../stdlib/fs-walk.luau"),
            Self::FsWatch => include_str!("../stdlib/fs-watch.luau"),
            Self::Env => include_str!("../stdlib/env.luau"),
            Self::EnvTypes => include_str!("../stdlib/env-types.luau"),
            Self::Host => include_str!("../stdlib/host.luau"),
            Self::Http => include_str!("../stdlib/http.luau"),
            Self::Io => include_str!("../stdlib/io.luau"),
            Self::IoTypes => include_str!("../stdlib/io-types.luau"),
            Self::Json => include_str!("../stdlib/json.luau"),
            Self::JsonRpc => include_str!("../stdlib/jsonrpc.luau"),
            Self::LuneFs => include_str!("../stdlib/lune-fs.luau"),
            Self::LuneProcess => include_str!("../stdlib/lune-process.luau"),
            Self::Mcp => include_str!("../stdlib/mcp.luau"),
            Self::Path => include_str!("../stdlib/path.luau"),
            Self::PathTypes => include_str!("../stdlib/path-types.luau"),
            Self::Process => include_str!("../stdlib/process.luau"),
            Self::Sse => include_str!("../stdlib/sse.luau"),
            Self::SseParser => include_str!("../stdlib/sse-parser.luau"),
            Self::Sqlite => include_str!("../stdlib/sqlite.luau"),
            Self::Task => include_str!("../stdlib/task.luau"),
            Self::TaskChannel => include_str!("../stdlib/task-channel.luau"),
            Self::TaskCore => include_str!("../stdlib/task-core.luau"),
            Self::TaskTypes => include_str!("../stdlib/task-types.luau"),
            Self::Tcp => include_str!("../stdlib/tcp.luau"),
            Self::Test => include_str!("../stdlib/test.luau"),
            Self::Toml => include_str!("../stdlib/toml.luau"),
            Self::Yaml => include_str!("../stdlib/yaml.luau"),
            Self::Regex => include_str!("../stdlib/regex.luau"),
            Self::Time => include_str!("../stdlib/time.luau"),
            Self::Base64 => include_str!("../stdlib/base64.luau"),
            Self::Gzip => include_str!("../stdlib/gzip.luau"),
            Self::Hash => include_str!("../stdlib/hash.luau"),
            Self::HashCore => include_str!("../stdlib/hash-core.luau"),
        }
    }
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NativeModule {
    Csv,
    Host,
    Json,
    JsonRpc,
    LuneFs,
    LuneProcess,
    SseParser,
    TaskCore,
    Toml,
    Yaml,
    Regex,
    Time,
    Base64,
    Gzip,
    Hash,
}

impl NativeModule {
    pub(crate) fn namespace(self) -> Option<Namespace> {
        match self {
            Self::LuneFs => Some(Namespace::LuneFs),
            Self::LuneProcess => Some(Namespace::LuneProcess),
            _ => None,
        }
    }

    pub(crate) fn initialize(self, lua: &mlua::Lua) -> mlua::Result<mlua::Table> {
        match self {
            Self::Csv => crate::csv::module(lua),
            Self::Host => host(lua),
            Self::Json => crate::json::module(lua),
            Self::JsonRpc => crate::jsonrpc::module(lua),
            Self::LuneFs => crate::namespaces::lune_fs(lua),
            Self::LuneProcess => crate::namespaces::captured_lune_process(lua),
            Self::SseParser => crate::sse::module(lua),
            Self::TaskCore => crate::task_scheduler::module(lua),
            Self::Toml => crate::toml::module(lua),
            Self::Yaml => crate::yaml::module(lua),
            Self::Regex => crate::regex::module(lua),
            Self::Time => crate::time::module(lua),
            Self::Base64 => crate::base64::module(lua),
            Self::Gzip => crate::gzip::module(lua),
            Self::Hash => crate::hash::module(lua),
        }
    }
}

/// `@fino/host` names the context and the arguments a script receives, for
/// the type checker. Its source imports every provider module to say what
/// the context holds, and running those imports would compile all of them for
/// a script that uses none. So its one function is here.
fn host(lua: &mlua::Lua) -> mlua::Result<mlua::Table> {
    unsafe extern "C-unwind" fn arguments(state: *mut mlua::ffi::lua_State) -> std::ffi::c_int {
        // SAFETY: Luau gives a C function room for its results. They are the
        // context and the arguments as they were passed, with nil for a
        // missing one.
        unsafe { mlua::ffi::lua_settop(state, 2) };
        2
    }

    let exports = lua.create_table()?;
    // SAFETY: the function has the signature Luau calls and no upvalues.
    let arguments = unsafe { lua.create_c_function(arguments) }?;
    exports.raw_set("arguments", arguments)?;
    Ok(exports)
}

#[cfg(test)]
mod tests {
    use mlua::chunk::{ChunkMode, Compiler};

    use super::*;

    fn module_in(file: &str) -> Module {
        let name = file.strip_suffix(".luau").unwrap();
        let spec = match name.strip_prefix("lune-") {
            Some(name) => format!("@lune/{name}"),
            None => format!("@fino/{name}"),
        };
        Module::named(&spec).unwrap_or_else(|| panic!("no standard module for stdlib/{file}"))
    }

    #[test]
    fn the_build_compiled_each_source_file_as_the_vm_would() {
        let files = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/stdlib")).unwrap();
        assert_eq!(BYTECODE.len(), files.count());
        let compiler = standard_module_compiler();
        for (file, bytecode) in BYTECODE {
            let module = module_in(file);
            assert_eq!(module.bytecode(), Some(*bytecode), "{file}");
            assert!(
                compiler.compile(module.source()).unwrap() == *bytecode,
                "{file}: the build's bytecode differs from the VM's compiler"
            );
        }
    }

    #[test]
    fn only_an_opted_in_vm_loads_bytecode_and_only_for_the_source_it_was_compiled_from() {
        let lua = mlua::Lua::new();
        let source = Module::Fs.source();
        assert_eq!(prebuilt(&lua, Module::Fs, source), None);
        use_prebuilt_standard_modules(&lua);
        assert_eq!(prebuilt(&lua, Module::Fs, source), Module::Fs.bytecode());
        assert!(Module::Fs.bytecode().is_some());
        assert_eq!(prebuilt(&lua, Module::Fs, "return {}"), None);
    }

    #[test]
    fn a_vm_that_refuses_the_bytecode_loads_the_source() {
        let lua = mlua::Lua::new();
        let load = |code: &[u8], mode: ChunkMode| {
            lua.load(code)
                .set_mode(mode)
                .set_name("@module.luau")
                .call::<String>(())
        };
        let compiled = Compiler::new().compile("return 'bytecode'").unwrap();
        assert_eq!(
            load_prebuilt(Some(&compiled), "return 'source'", load).unwrap(),
            "bytecode"
        );
        assert_eq!(
            load_prebuilt(None, "return 'source'", load).unwrap(),
            "source"
        );
        // Luau reads the version in the first byte before anything else, and
        // no longer reads version 1.
        let mut other_version = compiled.clone();
        other_version[0] = 1;
        let refused = load(&other_version, ChunkMode::Binary)
            .unwrap_err()
            .to_string();
        assert!(refused.contains("bytecode version mismatch"), "{refused}");
        assert_eq!(
            load_prebuilt(Some(&other_version), "return 'source'", load).unwrap(),
            "source"
        );
        // An error in the source is still the caller's to see.
        let broken = load_prebuilt(Some(&other_version), "return (", load)
            .unwrap_err()
            .to_string();
        assert!(broken.contains("module.luau:1:"), "{broken}");
    }

    #[test]
    fn a_traceback_through_bytecode_is_the_one_through_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("probe.luau");
        std::fs::write(
            &path,
            r#"local array = require("@fino/array")
local function failing() error("from the callback") end
local function none() return nil end
return {
    through = function() return select(2, xpcall(array.map, debug.traceback, failing, {1})) end,
    inside = function() return select(2, xpcall(array.map, debug.traceback, none, {1})) end,
    named = function() return table.concat({debug.info(array.map, "sln")}, " ") end,
}
"#,
        )
        .unwrap();
        let report = |prebuilt: bool| {
            let lua = mlua::Lua::new();
            if prebuilt {
                use_prebuilt_standard_modules(&lua);
            }
            let probe = crate::load_module(&lua, &path).unwrap();
            ["through", "inside", "named"].map(|name| {
                let function: mlua::Function = probe.get(name).unwrap();
                function.call::<String>(()).unwrap()
            })
        };
        let from_source = report(false);
        assert_eq!(report(true), from_source);
        let [through, inside, named] = from_source;
        assert!(
            through.contains("@fino/array.luau:") && through.contains(" function map\n"),
            "{through}"
        );
        assert!(
            inside.contains("@fino/array.luau:") && inside.contains("returned nil"),
            "{inside}"
        );
        assert!(
            named.starts_with("@fino/array.luau ") && named.ends_with(" map"),
            "{named}"
        );
    }

    #[test]
    fn only_an_opted_in_vm_interprets_modules_that_do_not_ask_for_native_code() {
        let lua = mlua::Lua::new();
        assert!(interpreting(&lua, "--!strict\nreturn 1").is_none());
        use_prebuilt_standard_modules(&lua);
        assert!(interpreting(&lua, "--!strict\nreturn 1").is_some());
        assert!(interpreting(&lua, "return 1").is_some());
        assert!(interpreting(&lua, "--!strict\n--!native\nreturn 1").is_none());
        assert!(interpreting(&lua, "--!native\r\nreturn 1").is_none());
        // Luau compiles the marked functions of such a module and no others.
        let marked = "local f = @native function() end\nreturn f";
        assert!(interpreting(&lua, marked).is_none());
        assert!(interpreting(&lua, Module::Http.source()).is_none());
        // Luau reads directives only from the lines that open the file.
        assert!(interpreting(&lua, "return 1\n--!native").is_some());
        // Each guard turns native code back on, so loads may follow one another.
        let function = lua.load("return 1 + 1").into_function().unwrap();
        assert_eq!(function.call::<i32>(()).unwrap(), 2);
    }
}
