//! Load a Fino module in a caller-owned Luau VM, or check its types without
//! executing its runtime code.
pub mod bundle;
mod check;
mod compiler;
mod csv;
mod environment;
mod frontend;
mod fs;
mod interrupt;
mod introspection;
mod json;
mod modules;
mod output;
mod paths;
mod process;
mod repl;
mod stdlib;

use std::path::Path;

pub use environment::environment;
pub use fs::{disk_filesystem, filesystem};
pub use interrupt::{InterruptHandle, Interrupted};
pub use introspection::remap_runtime_error;
pub use mlua;
use mlua::{Function, Lua, Table, Value};
pub use output::{standard_io, standard_output};
pub use paths::native_paths;
pub use process::ProcessError;
pub use repl::{Repl, ReplInput};

/// A runnable file. A top-level Luau script is a callable chunk that takes
/// the same `(ctx, argv)` tables as a module's `main` function.
pub enum Entry {
    Module(Table),
    Script(Function),
}

/// Load a module's exports or compile a top-level Luau script for execution
/// by the caller. Scripts are not evaluated or cached by this loader.
/// If the path is already cached as a module, return those exports.
pub fn load_entry(lua: &Lua, path: &Path) -> mlua::Result<Entry> {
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

/// Construct a context with Fino's process provider. Embedders can pass an
/// application-defined table instead. Creating this table installs no globals
/// or signal handlers.
pub fn standard_context(lua: &Lua, interrupt: InterruptHandle) -> mlua::Result<Table> {
    let ctx = lua.create_table()?;
    ctx.raw_set("process", process::module(lua, interrupt)?)?;
    Ok(ctx)
}

/// Check the reachable module graph. Runtime entry points stay dormant.
pub fn check_file(path: &Path) -> Result<(), String> {
    check::check_file(path)
}

/// Return a module's Luau source, expanding macros for Fino files.
pub fn emit_file(path: &Path) -> Result<String, String> {
    let canonical = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let module = modules::ModuleSource::read(&canonical)?;
    Ok(module.generated.map_or(module.original, |code| code.text))
}
