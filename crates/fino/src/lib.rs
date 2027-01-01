//! Load a Fino module in a caller-owned Luau VM, or check its types without
//! executing its runtime code.
mod base64;
pub mod bundle;
mod check;
mod csv;
mod data_tables;
mod environment;
mod errors;
mod event_loop;
mod exit;
mod fs;
mod gzip;
mod hash;
mod http;
mod interrupt;
mod introspection;
mod json;
pub mod jsonrpc;
#[cfg(test)]
#[path = "../tests/support/loopback.rs"]
mod loopback;
#[cfg(feature = "mcp")]
pub mod mcp;
mod modules;
mod namespaces;
mod network;
mod output;
mod paths;
mod process;
mod regex;
mod repl;
mod repl_text;
mod scoped_call;
mod seconds;
#[cfg(feature = "sqlite")]
pub mod sqlite;
mod stdlib;
mod taro;
mod task_clock;
mod task_resources;
mod task_scheduler;
mod task_worker;
mod tcp;
mod time;
mod toml;
mod yaml;

use std::{path::Path, time::Duration};

pub use check::{
    CheckDiagnostic, CheckPosition, CheckRange, CheckReport, CheckSeverity,
    file_report as check_file_report, inline_report as check_inline_report,
};
pub use environment::environment;
pub use errors::shorten_caught_errors;
pub use exit::ScriptExit;
#[cfg(feature = "lua-conversion")]
pub use fino_convert as lua_conversion;
pub use fs::{bounded_file_reader, disk_filesystem, filesystem};
pub use http::HttpError;
pub use interrupt::{DeadlineExceeded, InterruptHandle, Interrupted};
pub use json::{encode_json, json_to_luau};
pub use mlua;
use mlua::{Function, IntoLuaMulti, Lua, Table, Value};
pub use modules::{FileChunkHook, freeze_builtins, restore_builtins, set_file_chunk_hook};
pub use namespaces::{Namespaces, install_lune_fs, install_lune_process};
#[doc(hidden)]
pub use output::{ClosedStdout, NoReader};
pub use output::{standard_io, standard_output};
pub use paths::native_paths;
pub use process::ProcessError;
#[cfg(unix)]
#[doc(hidden)]
pub use process::child_guard;
pub use repl::{Repl, ReplInput};
pub use scoped_call::call;
#[doc(hidden)]
pub use scoped_call::uncaught_in_thread;
pub use stdlib::{standard_module_compiler, use_prebuilt_standard_modules};
pub use tcp::TcpError;

/// A runnable file. A top-level script is a callable chunk that takes
/// the same `(ctx, argv)` tables as a module's `main` function.
pub enum Entry {
    Module(Table),
    Script(Function),
}

/// The language used to compile inline source.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub enum InlineLanguage {
    Luau,
}

impl InlineLanguage {
    pub(crate) fn path(self) -> &'static Path {
        Path::new(match self {
            Self::Luau => "<eval>.luau",
        })
    }
}

/// Compile inline source in the caller's VM. Relative imports resolve from
/// the working directory at load time. Call the chunk with `(ctx, argv)`.
pub fn load_inline(lua: &Lua, language: InlineLanguage, source: &str) -> mlua::Result<Function> {
    modules::load_inline(lua, language, source)
}

/// Check inline source and its imports without executing the compiled chunk.
pub fn check_inline(language: InlineLanguage, source: &str) -> Result<(), String> {
    check_inline_with_namespaces(language, source, Namespaces::default())
}

/// Check inline source with an explicit set of optional built-in imports.
pub fn check_inline_with_namespaces(
    language: InlineLanguage,
    source: &str,
    namespaces: Namespaces,
) -> Result<(), String> {
    check::check_inline(language, source, namespaces)
}

/// Load a module's exports or compile a top-level script for execution
/// by the caller. Scripts are not evaluated or cached by this loader.
/// If the path is already cached as a module, return those exports.
pub fn load_entry(lua: &Lua, path: &Path) -> mlua::Result<Entry> {
    load_file(lua, path).map(|file| file.entry)
}

/// An entry file and its result-display convention for a command-line runner.
pub struct LoadedFile {
    pub entry: Entry,
    pub print_result: bool,
}

/// Load an entry file and tell a runner whether to print its first result.
pub fn load_file(lua: &Lua, path: &Path) -> mlua::Result<LoadedFile> {
    modules::prepare_entry(lua, path, None)?.into_file(path)
}

/// Load the file that the CLI runs. An unmarked Luau chunk runs here with
/// `ctx` and `argv` as its `...`. If it finishes with nil, there is no
/// function left to call.
#[doc(hidden)]
pub fn load_file_for_run(
    lua: &Lua,
    path: &Path,
    ctx: &Table,
    argv: &Table,
) -> mlua::Result<Option<LoadedFile>> {
    let args = (ctx, argv).into_lua_multi(lua)?;
    modules::prepare_entry(lua, path, Some(args))?.for_run(path)
}

/// Load the file whose named task the CLI runs. An unmarked Luau chunk that
/// finishes with nil exports no tasks.
#[doc(hidden)]
pub fn load_file_for_task(lua: &Lua, path: &Path) -> mlua::Result<Option<LoadedFile>> {
    modules::prepare_entry(lua, path, None)?.for_run(path)
}

pub(crate) enum PreparedEntry {
    Script {
        function: Function,
        print_result: bool,
    },
    Export {
        value: Value,
        luau: bool,
    },
}

impl PreparedEntry {
    fn into_file(self, path: &Path) -> mlua::Result<LoadedFile> {
        match self {
            Self::Script {
                function,
                print_result,
            } => Ok(LoadedFile {
                entry: Entry::Script(function),
                print_result,
            }),
            Self::Export { value, .. } => Ok(LoadedFile {
                entry: Entry::Module(module_exports(path, value)?),
                print_result: false,
            }),
        }
    }

    fn for_run(self, path: &Path) -> mlua::Result<Option<LoadedFile>> {
        if matches!(
            self,
            Self::Export {
                value: Value::Nil,
                luau: true
            }
        ) {
            return Ok(None);
        }
        self.into_file(path).map(Some)
    }
}

/// Evaluate a file and return its exports in the supplied VM. Imports in that
/// VM share their module cache. The caller retains control of native codegen,
/// globals, and the capabilities passed to exported functions.
pub fn load_module(lua: &Lua, path: &Path) -> mlua::Result<Table> {
    let export = modules::eval_file(lua, path)?;
    module_exports(path, export)
}

/// Evaluate a test file and return its cases. The ones that `deftest` of
/// `@taro/test` defined come first, in order. A file that exports a table has
/// its named functions as cases, in the order of their names. Without any
/// `deftest` it has to export one.
#[doc(hidden)]
pub fn load_tests(lua: &Lua, path: &Path) -> mlua::Result<Vec<(String, Function)>> {
    let suite = modules::eval_file(lua, path)?;
    let mut tests = taro::defined_tests(lua)?;
    if !tests.is_empty() && !suite.is_table() {
        return Ok(tests);
    }
    let invalid = |message: &str| mlua::Error::external(message);
    let mut cases = std::collections::BTreeMap::new();
    for entry in module_exports(path, suite)?.pairs::<Value, Value>() {
        InterruptHandle::check_active()?;
        let (Value::String(name), Value::Function(case)) = entry? else {
            return Err(invalid(
                "test suites must export a table of named functions",
            ));
        };
        let name = name
            .to_str()
            .map_err(|_| invalid("test names must be UTF-8"))?;
        if name.trim().is_empty() {
            return Err(invalid("test names must be nonempty"));
        }
        cases.insert(name.to_string(), case);
    }
    tests.extend(cases);
    Ok(tests)
}

fn module_exports(path: &Path, export: Value) -> mlua::Result<Table> {
    match export {
        Value::Table(exports) => Ok(exports),
        value => Err(mlua::Error::runtime(format!(
            "{}: expected a module export table, got {}",
            path.display(),
            value.type_name()
        ))),
    }
}

/// Construct a context with Fino's process provider and task clock. Embedders can pass an
/// application-defined table instead. Creating this table installs no globals
/// or signal handlers.
pub fn standard_context(lua: &Lua, interrupt: InterruptHandle) -> mlua::Result<Table> {
    let ctx = lua.create_table()?;
    ctx.raw_set("task", task_clock::module(lua, interrupt.clone())?)?;
    ctx.raw_set("process", process::module(lua, interrupt)?)?;
    Ok(ctx)
}

/// Limits the host places on the standard HTTP provider.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct HttpLimits {
    /// Connections one `http.listen` server keeps open at a time. Further
    /// peers wait in the listen backlog until a connection closes.
    pub server_connections: usize,
    /// How long a listener gives a request head to arrive, and then its body.
    pub server_read_timeout: Duration,
    /// How long a listener keeps a connection that is between requests.
    pub server_idle_timeout: Duration,
    /// How long a listener keeps a peer that takes no response bytes,
    /// counted from the last bytes its system took. That system reports
    /// room a step of its receive window at a time, so a client that reads
    /// less than a step in this time, about 200 kB on loopback, can be
    /// closed like one that reads nothing.
    pub server_write_timeout: Duration,
    /// Response bytes one listener holds for peers that have not taken them
    /// yet, across all its connections. No writer waits for it: a listener
    /// that needs more room closes the peers that have gone longest without
    /// taking anything.
    pub server_output_buffer: usize,
}

impl Default for HttpLimits {
    fn default() -> Self {
        Self {
            server_connections: http::server::DEFAULT_CONNECTIONS,
            server_read_timeout: http::server::READ_TIMEOUT,
            server_idle_timeout: http::server::IDLE_TIMEOUT,
            server_write_timeout: http::server::WRITE_TIMEOUT,
            server_output_buffer: http::server::OUTPUT_BUFFER,
        }
    }
}

impl HttpLimits {
    /// Replace the number of connections one listener keeps open.
    pub fn with_server_connections(mut self, connections: usize) -> Self {
        self.server_connections = connections;
        self
    }

    /// Replace the time a listener gives a request head, and then its body.
    pub fn with_server_read_timeout(mut self, timeout: Duration) -> Self {
        self.server_read_timeout = timeout;
        self
    }

    /// Replace the time a listener keeps a connection between requests.
    pub fn with_server_idle_timeout(mut self, timeout: Duration) -> Self {
        self.server_idle_timeout = timeout;
        self
    }

    /// Replace the time a listener keeps a peer that takes no response bytes.
    pub fn with_server_write_timeout(mut self, timeout: Duration) -> Self {
        self.server_write_timeout = timeout;
        self
    }

    /// Replace the unsent response bytes one listener holds.
    pub fn with_server_output_buffer(mut self, bytes: usize) -> Self {
        self.server_output_buffer = bytes;
        self
    }
}

/// Grant the standard outbound HTTP and WebSocket clients and plain loopback listeners.
pub fn install_http(lua: &Lua, ctx: &Table) -> mlua::Result<()> {
    install_http_with_limits(lua, ctx, None, HttpLimits::default())
}

/// Grant the HTTP provider with the supplied PEM certificates as HTTPS and WSS trust roots.
pub fn install_http_with_ca(lua: &Lua, ctx: &Table, ca_pem: &[u8]) -> mlua::Result<()> {
    install_http_with_limits(lua, ctx, Some(ca_pem), HttpLimits::default())
}

/// Grant the HTTP provider with the host's limits. `ca_pem` replaces the
/// bundled HTTPS and WSS trust roots when it is supplied.
pub fn install_http_with_limits(
    lua: &Lua,
    ctx: &Table,
    ca_pem: Option<&[u8]>,
    limits: HttpLimits,
) -> mlua::Result<()> {
    let trust = ca_pem
        .map(|pem| http::tls::custom_ca(pem).map_err(mlua::Error::external))
        .transpose()?;
    ctx.raw_set("http", http::module(lua, trust, limits)?)
}

/// Grant plain and verified TLS outbound TCP connections and plain loopback listeners.
pub fn install_tcp(lua: &Lua, ctx: &Table) -> mlua::Result<()> {
    ctx.raw_set("tcp", tcp::module(lua, None)?)
}

/// Grant the TCP provider with the supplied PEM certificates as its TLS trust roots.
pub fn install_tcp_with_ca(lua: &Lua, ctx: &Table, ca_pem: &[u8]) -> mlua::Result<()> {
    let trust = tcp::custom_ca(ca_pem)?;
    ctx.raw_set("tcp", tcp::module(lua, Some(trust))?)
}

/// Check the reachable module graph. Runtime entry points stay dormant.
pub fn check_file(path: &Path) -> Result<(), String> {
    check_file_with_namespaces(path, Namespaces::default())
}

/// Check a file for a host that supplies the given optional namespaces.
pub fn check_file_with_namespaces(path: &Path, namespaces: Namespaces) -> Result<(), String> {
    check::check_file(path, namespaces)
}
