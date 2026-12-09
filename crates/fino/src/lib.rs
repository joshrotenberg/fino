//! Load a Fino module in a caller-owned Luau VM, or check its types without
//! executing its runtime code.
pub mod bundle;
mod check;
mod compiler;
mod csv;
mod environment;
mod frontend;
mod fs;
mod http;
mod interrupt;
mod introspection;
mod json;
#[cfg(feature = "mcp")]
pub mod mcp;
mod modules;
mod namespaces;
mod output;
mod paths;
mod process;
mod repl;
mod stdlib;
mod task_clock;
mod task_resources;

use std::path::Path;

pub use environment::environment;
pub use fs::{disk_filesystem, filesystem};
pub use http::HttpError;
pub use interrupt::{DeadlineExceeded, InterruptHandle, Interrupted};
pub use introspection::remap_runtime_error;
pub use json::{encode_json, json_to_luau};
pub use mlua;
use mlua::{Function, Lua, Table, Value};
pub use namespaces::{Namespaces, install_lune_fs};
pub use output::{standard_io, standard_output};
pub use paths::native_paths;
pub use process::ProcessError;
pub use repl::{Repl, ReplInput};

/// A runnable file. A top-level script is a callable chunk that takes
/// the same `(ctx, argv)` tables as a module's `main` function.
pub enum Entry {
    Module(Table),
    Script(Function),
}

/// The language used to compile inline source.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub enum InlineLanguage {
    Fino,
    Luau,
}

impl InlineLanguage {
    pub(crate) fn path(self) -> &'static Path {
        Path::new(match self {
            Self::Fino => "<eval>.fino",
            Self::Luau => "<eval>.luau",
        })
    }
}

/// Compile inline source in the caller's VM. Relative imports resolve from
/// the working directory at load time. Call the chunk with `(ctx, argv)`.
pub fn load_inline(lua: &Lua, language: InlineLanguage, source: &str) -> mlua::Result<Function> {
    modules::load_inline(lua, language, source).map_err(|error| remap_runtime_error(lua, error))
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
    modules::load_entry(lua, path).map_err(|error| remap_runtime_error(lua, error))
}

/// Evaluate a file and return its exports in the supplied VM. Imports in that
/// VM share their module cache. The caller retains control of native codegen,
/// globals, and the capabilities passed to exported functions.
pub fn load_module(lua: &Lua, path: &Path) -> mlua::Result<Table> {
    let export = modules::eval_file(lua, path).map_err(|error| remap_runtime_error(lua, error))?;
    module_exports(path, export)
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

/// Grant the standard HTTP client and loopback listener in a caller-owned context.
pub fn install_http(lua: &Lua, ctx: &Table) -> mlua::Result<()> {
    ctx.raw_set("http", http::module(lua)?)
}

/// Check the reachable module graph. Runtime entry points stay dormant.
pub fn check_file(path: &Path) -> Result<(), String> {
    check_file_with_namespaces(path, Namespaces::default())
}

/// Check a file for a host that supplies the given optional namespaces.
pub fn check_file_with_namespaces(path: &Path, namespaces: Namespaces) -> Result<(), String> {
    check::check_file(path, namespaces)
}

/// Return a module's Luau source, expanding macros for Fino files.
pub fn emit_file(path: &Path) -> Result<String, String> {
    let canonical = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let module = modules::ModuleSource::read(&canonical)?;
    Ok(module.generated.map_or(module.original, |code| code.text))
}
