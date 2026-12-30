//! Sources shipped with the runner and the Rust library.

use crate::namespaces::Namespace;

pub(crate) fn is_standard_path(spec: &str) -> bool {
    spec.starts_with("@fino/") || spec.starts_with("@lune/")
}

pub(crate) fn unknown_module(spec: &str) -> String {
    format!("unknown standard module {spec:?}")
}

/// Set on a VM by [`interpret_standard_modules`].
struct Interpreted;

/// Load the Luau source of Fino's standard modules into `lua` without native
/// code from now on.
///
/// A VM with native code generation compiles each chunk in full as it loads.
/// For the standard modules that costs a script about 2 ms for each of
/// `@fino/fs`, `@fino/process` and `@fino/task` before it runs, and most of
/// that code only passes its arguments on to the host. A module that starts
/// with `--!native` keeps its native code.
///
/// Call this only on a VM that has native code generation enabled, and leave
/// it enabled: Fino turns it off around each of these loads and on again
/// afterwards, and mlua cannot say which state it was in.
pub fn interpret_standard_modules(lua: &mlua::Lua) {
    lua.set_app_data(Interpreted);
}

/// Keeps native code generation off until dropped.
pub(crate) struct Interpreting<'lua>(&'lua mlua::Lua);

impl Drop for Interpreting<'_> {
    fn drop(&mut self) {
        self.0.enable_jit(true);
    }
}

/// Start loading a standard module from `source` the way its VM asked for.
pub(crate) fn interpreting<'lua>(lua: &'lua mlua::Lua, source: &str) -> Option<Interpreting<'lua>> {
    lua.app_data_ref::<Interpreted>()?;
    let mut directives = source.lines().take_while(|line| line.starts_with("--!"));
    if directives.any(|line| line.trim_end() == "--!native") {
        return None;
    }
    lua.enable_jit(false);
    Some(Interpreting(lua))
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum Module {
    Agent,
    Array,
    ArraySort,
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
    LuaWrapperHost,
    LuaWrapperLuv,
    LuaWrapperJson,
    LuaWrapperStdin,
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
}

impl Module {
    pub(crate) fn named(spec: &str) -> Option<Self> {
        match spec {
            "@fino/agent" => Some(Self::Agent),
            "@fino/array" => Some(Self::Array),
            "@fino/array-sort" => Some(Self::ArraySort),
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
            "@fino/lua-wrapper-host" => Some(Self::LuaWrapperHost),
            "@fino/lua-wrapper-host/luv" => Some(Self::LuaWrapperLuv),
            "@fino/lua-wrapper-host/dkjson" => Some(Self::LuaWrapperJson),
            "@fino/lua-wrapper-host/posix-stdin" => Some(Self::LuaWrapperStdin),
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
            _ => None,
        }
    }

    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Agent => "@fino/agent.luau",
            Self::Array => "@fino/array.luau",
            Self::ArraySort => "@fino/array-sort.luau",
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
            Self::LuaWrapperHost => "@fino/lua-wrapper-host.luau",
            Self::LuaWrapperLuv => "@fino/lua-wrapper-host/luv.luau",
            Self::LuaWrapperJson => "@fino/lua-wrapper-host/dkjson.luau",
            Self::LuaWrapperStdin => "@fino/lua-wrapper-host/posix-stdin.luau",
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
        }
    }

    pub(crate) fn native(self) -> Option<NativeModule> {
        match self {
            Self::Csv => Some(NativeModule::Csv),
            Self::Json => Some(NativeModule::Json),
            Self::JsonRpc => Some(NativeModule::JsonRpc),
            Self::LuneFs => Some(NativeModule::LuneFs),
            Self::LuneProcess => Some(NativeModule::LuneProcess),
            Self::SseParser => Some(NativeModule::SseParser),
            Self::Toml => Some(NativeModule::Toml),
            Self::Yaml => Some(NativeModule::Yaml),
            Self::Regex => Some(NativeModule::Regex),
            Self::Time => Some(NativeModule::Time),
            Self::Base64 => Some(NativeModule::Base64),
            Self::Gzip => Some(NativeModule::Gzip),
            Self::Hash => Some(NativeModule::Hash),
            _ => None,
        }
    }

    pub(crate) fn namespace(self) -> Option<Namespace> {
        match self {
            Self::Mcp => Some(Namespace::Mcp),
            _ => self.native().and_then(NativeModule::namespace),
        }
    }

    pub(crate) fn source(self) -> &'static str {
        match self {
            Self::Agent => include_str!("../stdlib/agent.luau"),
            Self::Array => include_str!("../stdlib/array.luau"),
            Self::ArraySort => include_str!("../stdlib/array-sort.luau"),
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
            Self::LuaWrapperHost => include_str!("../stdlib/lua-wrapper-host.luau"),
            Self::LuaWrapperLuv => "return require('@fino/lua-wrapper-host').luv",
            Self::LuaWrapperJson => "return require('@fino/lua-wrapper-host').dkjson",
            Self::LuaWrapperStdin => "return require('@fino/lua-wrapper-host').stdin",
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
        }
    }
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NativeModule {
    Csv,
    Json,
    JsonRpc,
    LuneFs,
    LuneProcess,
    SseParser,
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
            Self::Json => crate::json::module(lua),
            Self::JsonRpc => crate::jsonrpc::module(lua),
            Self::LuneFs => crate::namespaces::lune_fs(lua),
            Self::LuneProcess => crate::namespaces::captured_lune_process(lua),
            Self::SseParser => crate::http::sse::module(lua),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_opted_in_vm_interprets_modules_that_do_not_ask_for_native_code() {
        let lua = mlua::Lua::new();
        assert!(interpreting(&lua, "--!strict\nreturn 1").is_none());
        interpret_standard_modules(&lua);
        assert!(interpreting(&lua, "--!strict\nreturn 1").is_some());
        assert!(interpreting(&lua, "return 1").is_some());
        assert!(interpreting(&lua, "--!strict\n--!native\nreturn 1").is_none());
        assert!(interpreting(&lua, "--!native\r\nreturn 1").is_none());
        // Luau reads directives only from the lines that open the file.
        assert!(interpreting(&lua, "return 1\n--!native").is_some());
        // Each guard turns native code back on, so loads may follow one another.
        let function = lua.load("return 1 + 1").into_function().unwrap();
        assert_eq!(function.call::<i32>(()).unwrap(), 2);
    }
}
