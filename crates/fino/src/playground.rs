//! Browser playground: Fino's own pure modules, loader and checker without
//! process, network, terminal or native-disk providers.
#![allow(dead_code, unused_imports)]

mod base64;
#[cfg(feature = "check")]
mod check;
mod csv;
mod data_tables;
mod gzip;
mod hash;
mod interrupt;
mod introspection;
mod json;
mod jsonrpc;
mod modules;
mod namespaces;
mod output;
mod paths;
mod regex;
mod stdlib;
mod task_clock;
mod task_resources;
mod time;
mod toml;
mod yaml;

// The SSE parser is pure, its parent module is not.
mod http {
    use std::fmt;
    const CHUNK: usize = 16 * 1024;
    #[derive(Clone, Debug)]
    pub struct HttpError {
        pub kind: &'static str,
        message: String,
    }
    impl HttpError {
        fn new(kind: &'static str, error: impl fmt::Display) -> Self {
            Self {
                kind,
                message: error.to_string(),
            }
        }
        fn lua(kind: &'static str, error: impl fmt::Display) -> mlua::Error {
            mlua::Error::external(Self::new(kind, error))
        }
    }
    impl fmt::Display for HttpError {
        fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(out, "@fino/http: {}: {}", self.kind, self.message)
        }
    }
    impl std::error::Error for HttpError {}
    pub(crate) mod sse;
}

mod fs {
    use mlua::{BorrowedStr, Error, Value};
    pub(crate) fn path_string(value: &Value, operation: &str) -> mlua::Result<BorrowedStr> {
        let Value::String(path) = value else {
            return Err(Error::runtime(format!("{operation} expects a string path")));
        };
        path.to_str()
            .map_err(|_| Error::runtime(format!("{operation} expects a UTF-8 path")))
    }
}

use std::{
    ffi::{CStr, CString, c_char},
    path::Path,
    time::{Duration, Instant},
};

pub use interrupt::{DeadlineExceeded, InterruptHandle, Interrupted};
pub use json::{encode_json, json_to_luau};
use mlua::{Error, Function, Lua, MultiValue, Table, Value};
pub use namespaces::Namespaces;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub enum InlineLanguage {
    Luau,
}

impl InlineLanguage {
    pub(crate) fn path(self) -> &'static Path {
        Path::new("<eval>.luau")
    }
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

const ENTRY: &str = "/main.luau";

fn context(lua: &Lua, interrupt: InterruptHandle) -> mlua::Result<Table> {
    let ctx = lua.create_table()?;
    ctx.raw_set("task", task_clock::module(lua, interrupt)?)?;
    ctx.raw_set("path", paths::native_paths(lua)?)?;
    ctx.raw_set("io", output::standard_io(lua)?)?;
    for name in ["fs", "process", "http", "tcp", "env", "sqlite", "mcp"] {
        let absent = lua.create_table()?;
        let meta = lua.create_table()?;
        meta.raw_set(
            "__index",
            lua.create_function(move |_, (_, key): (Value, String)| -> mlua::Result<()> {
                Err(Error::runtime(format!(
                    "ctx.{name}.{key} is not available in the browser playground"
                )))
            })?,
        )?;
        absent.set_metatable(Some(meta))?;
        ctx.raw_set(name, absent)?;
    }
    Ok(ctx)
}

fn run(source: &str, timeout: Duration) -> mlua::Result<()> {
    std::fs::write(ENTRY, source).map_err(Error::external)?;
    let lua = Lua::new();
    lua.set_memory_limit(256 * 1024 * 1024)?;
    let interrupt = InterruptHandle::default();
    interrupt.install_vm_hook(&lua);
    interrupt.run_until(Instant::now() + timeout, || {
        let ctx = context(&lua, interrupt.clone())?;
        let argv = lua.create_table()?;
        let (function, print) = match modules::prepare_entry(&lua, Path::new(ENTRY))? {
            PreparedEntry::Script {
                function,
                print_result,
            } => (function, print_result),
            PreparedEntry::Export {
                value: Value::Nil, ..
            } => return Ok(()),
            PreparedEntry::Export {
                value: Value::Table(exports),
                ..
            } => {
                let main = exports
                    .raw_get::<Option<Function>>("main")?
                    .ok_or_else(|| Error::runtime(format!("{ENTRY}: missing function \"main\"")))?;
                (main, true)
            }
            PreparedEntry::Export { value, .. } => {
                return Err(Error::runtime(format!(
                    "{ENTRY}: expected a module export table, got {}",
                    value.type_name()
                )));
            }
        };
        let values: MultiValue = function.call((ctx, argv))?;
        if print
            && let Some(value) = values.front()
            && !value.is_nil()
        {
            println!("{}", value.to_string()?);
        }
        Ok(())
    })
}

fn c_string(text: String) -> *mut c_char {
    CString::new(text.replace('\0', "\u{fffd}"))
        .unwrap()
        .into_raw()
}

/// Returns null on success or an error message to pass to `fino_free`.
/// # Safety
/// `source` must be a NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fino_run(source: *const c_char, timeout_ms: u32) -> *mut c_char {
    let source = unsafe { CStr::from_ptr(source) }.to_string_lossy();
    match run(&source, Duration::from_millis(timeout_ms.into())) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => c_string(error.to_string()),
    }
}

/// Returns the `fino check --format json` report as text.
/// # Safety
/// `source` must be a NUL-terminated UTF-8 string.
#[cfg(feature = "check")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fino_check(source: *const c_char) -> *mut c_char {
    let source = unsafe { CStr::from_ptr(source) }.to_string_lossy();
    if let Err(error) = std::fs::write(ENTRY, source.as_ref()) {
        return c_string(error.to_string());
    }
    let report = check::file_report(Path::new(ENTRY), Namespaces::default());
    c_string(serde_json::to_string(&report).unwrap())
}

/// # Safety
/// `text` must come from this module and be freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fino_free(text: *mut c_char) {
    if !text.is_null() {
        drop(unsafe { CString::from_raw(text) });
    }
}

fn main() {}
