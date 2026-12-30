//! Carry a Luau error value through a native function that runs a script callback.
//!
//! mlua turns an error that is neither a string nor one of its own error
//! objects into text before Rust sees it. A provider that opens a resource,
//! runs a callback and cleans up would therefore replace a raised table with
//! its address. [`function`] and [`call`] work as a pair. `call` runs the
//! callback and keeps the raised value beside the usual text. `function` raises
//! that same value again once the provider has cleaned up. Strings and native
//! errors take the path they take in mlua, with the same text and traceback.

use std::{
    ffi::{CStr, c_int},
    fmt,
    sync::Arc,
};

use mlua::{
    Error, FromLuaMulti, Function, IntoLuaMulti, Lua, MultiValue, RegistryKey, Table, Value, ffi,
};

const SUPPORT: &str = "fino.scoped_call";
/// The debug name of the C functions below, and their line in a traceback.
const FRAME: &CStr = c"fino scoped call";
const FRAME_LINE: &str = "\n\t[C]: in function 'fino scoped call'";

/// A raised Luau value that is not a string, with the error mlua would report.
#[derive(Debug)]
struct Raised {
    value: RegistryKey,
    cause: Error,
}

impl fmt::Display for Raised {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.cause.fmt(f)
    }
}

impl std::error::Error for Raised {}

/// Run a script callback inside a native function made by [`function`].
pub fn call<R: FromLuaMulti>(
    lua: &Lua,
    callback: &Function,
    args: impl IntoLuaMulti,
) -> mlua::Result<R> {
    let support = support(lua)?;
    let mut values = args.into_lua_multi(lua)?;
    values.push_front(Value::Function(callback.clone()));
    values.push_front(support.raw_get("handler")?);
    let mut results: MultiValue = support.raw_get::<Function>("protected")?.call(values)?;
    let status = results.pop_front().and_then(|status| status.as_i32());
    if status == Some(ffi::LUA_OK) {
        return R::from_lua_multi(results, lua);
    }
    Err(match results.pop_front() {
        Some(Value::Error(error)) => without_frames(*error),
        // Luau reports exhausted memory without the handler's error object.
        value => {
            let text = value.unwrap_or(Value::Nil).to_string()?;
            if status == Some(ffi::LUA_ERRMEM) {
                Error::MemoryError(text)
            } else {
                Error::RuntimeError(text)
            }
        }
    })
}

/// Create a native function that raises the original value of a failed [`call`].
pub(crate) fn function<A: FromLuaMulti>(
    lua: &Lua,
    body: impl Fn(&Lua, A) -> mlua::Result<MultiValue> + 'static,
) -> mlua::Result<Function> {
    raising(
        lua,
        lua.create_function(move |lua, args: A| settle(lua, body(lua, args)))?,
    )
}

/// Wrap a native function whose result comes from [`settle`].
pub(crate) fn raising(lua: &Lua, native: Function) -> mlua::Result<Function> {
    // SAFETY: the closure owns its one upvalue, and `raise_failure` follows the
    // stack contract of a Lua C function.
    let raising: Function = unsafe {
        lua.exec_raw(native, |state| {
            ffi::lua_pushcclosurek(state, raise_failure, FRAME.as_ptr(), 1, None);
        })?
    };
    support(lua)?
        .raw_get::<Table>("raising")?
        .raw_set(&raising, true)?;
    Ok(raising)
}

/// Turn a result into the values that a [`raising`] function expects: true and
/// the results, or false and the value to raise.
pub(crate) fn settle(lua: &Lua, result: mlua::Result<MultiValue>) -> mlua::Result<MultiValue> {
    let error = match result {
        Ok(mut values) => {
            values.push_front(Value::Boolean(true));
            return Ok(values);
        }
        Err(error) => error,
    };
    let support = support(lua)?;
    // mlua adds the stack to an error that leaves a native function.
    let traceback = traceback(lua)?;
    let wrap = |cause: Error| {
        Value::Error(Box::new(Error::CallbackError {
            traceback,
            cause: cause.into(),
        }))
    };
    let raised = match &error {
        // An error with added context has to report that context.
        Error::ExternalError(source) => source.downcast_ref::<Raised>(),
        _ => None,
    };
    let value = match raised {
        Some(raised) => {
            let value: Value = lua.registry_value(&raised.value)?;
            origins(&support)?.raw_set(origin_key(&value), wrap(raised.cause.clone()))?;
            value
        }
        None => wrap(error),
    };
    (false, value).into_lua_multi(lua)
}

/// Per-VM functions and tables. `origins` maps a value raised by a native
/// function to its earlier error, because raising it again loses that stack.
fn support(lua: &Lua) -> mlua::Result<Table> {
    if let Some(support) = lua.named_registry_value::<Option<Table>>(SUPPORT)? {
        return Ok(support);
    }
    let support = lua.create_table()?;
    let weak = lua.create_table_from([("__mode", "k")])?;
    for name in ["origins", "raising"] {
        let table = lua.create_table()?;
        table.set_metatable(Some(weak.clone()))?;
        support.raw_set(name, table)?;
    }
    // SAFETY: `protected_call` follows the stack contract of a Lua C function.
    let protected: Function = unsafe {
        lua.exec_raw((), |state| {
            ffi::lua_pushcfunctiond(state, protected_call, FRAME.as_ptr());
        })?
    };
    support.raw_set("protected", protected)?;
    support.raw_set("handler", lua.create_function(describe)?)?;
    lua.set_named_registry_value(SUPPORT, &support)?;
    Ok(support)
}

fn origins(support: &Table) -> mlua::Result<Table> {
    support.raw_get("origins")
}

/// Values without an identity share one slot. It is read only while the native
/// function that filled it is raising.
fn origin_key(value: &Value) -> Value {
    if has_identity(value) {
        value.clone()
    } else {
        Value::Boolean(true)
    }
}

fn has_identity(value: &Value) -> bool {
    matches!(
        value,
        Value::Table(_)
            | Value::UserData(_)
            | Value::Function(_)
            | Value::Thread(_)
            | Value::Buffer(_)
    )
}

/// Whether the error comes from a [`raising`] function that passes a value on.
fn passes_on(lua: &Lua, support: &Table) -> mlua::Result<bool> {
    // Level 0 is the message handler.
    match lua.inspect_stack(1, |frame| frame.function()) {
        Some(function) => support.raw_get::<Table>("raising")?.raw_get(function),
        None => Ok(false),
    }
}

/// Message handler. It returns the error that mlua would have built.
fn describe(lua: &Lua, value: Value) -> mlua::Result<Value> {
    if matches!(value, Value::Error(_)) {
        return Ok(value);
    }
    let support = support(lua)?;
    let origin = match origins(&support)?.raw_get(origin_key(&value))? {
        Value::Error(origin) if !matches!(value, Value::String(_)) => Some(*origin),
        _ => None,
    };
    let passed_on = passes_on(lua, &support)?;
    let cause = match origin {
        // The value passes through a second native function on its way out.
        Some(origin) if passed_on => origin,
        origin => {
            let mut text = format!("{}\n{}", value.to_string()?, traceback(lua)?);
            // The script caught the value and raised it again.
            if let Some(origin) = origin.filter(|_| has_identity(&value)) {
                text = format!("{text}\nearlier error with this value:\n{origin}");
            }
            Error::RuntimeError(text)
        }
    };
    Ok(Value::Error(Box::new(match value {
        Value::String(_) => cause,
        value => Error::external(Raised {
            value: lua.create_registry_value(value)?,
            cause,
        }),
    })))
}

/// The traceback mlua would add in the running native function.
fn traceback(lua: &Lua) -> mlua::Result<String> {
    Ok(lua
        .traceback(None, 0)?
        .to_string_lossy()
        .replace(FRAME_LINE, ""))
}

/// Remove this module's frames from the tracebacks that mlua made.
fn without_frames(error: Error) -> Error {
    match error {
        Error::RuntimeError(text) => Error::RuntimeError(text.replace(FRAME_LINE, "")),
        Error::CallbackError { traceback, cause } => Error::CallbackError {
            traceback: traceback.replace(FRAME_LINE, ""),
            cause: without_frames(Arc::unwrap_or_clone(cause)).into(),
        },
        error => error,
    }
}

/// Call argument 2 with the remaining arguments and argument 1 as its message
/// handler. Return the status and then the results or the handled error.
unsafe extern "C-unwind" fn protected_call(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: `call` supplies the handler and the callback. No Rust value with
    // a destructor is live while Luau can raise.
    unsafe {
        let args = ffi::lua_gettop(state) - 2;
        let status = ffi::lua_pcall(state, args, ffi::LUA_MULTRET, 1);
        ffi::luaL_checkstack(state, 1, c"too many callback results".as_ptr());
        ffi::lua_pushinteger(state, status.into());
        ffi::lua_replace(state, 1);
        ffi::lua_gettop(state)
    }
}

/// Call the native function in the upvalue and raise the value of a failure.
unsafe extern "C-unwind" fn raise_failure(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: `raising` stores the native function, which returns a boolean
    // first. No Rust value with a destructor is live while Luau can raise.
    unsafe {
        let args = ffi::lua_gettop(state);
        ffi::luaL_checkstack(state, 1, c"too many arguments".as_ptr());
        ffi::lua_pushvalue(state, ffi::lua_upvalueindex(1));
        ffi::lua_insert(state, 1);
        ffi::lua_call(state, args, ffi::LUA_MULTRET);
        if ffi::lua_toboolean(state, 1) == 0 {
            ffi::lua_settop(state, 2);
            ffi::lua_error(state);
        }
        ffi::lua_gettop(state) - 1
    }
}
