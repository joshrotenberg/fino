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
    fmt, ptr,
    sync::Arc,
};

use mlua::{
    Error, FromLuaMulti, Function, IntoLuaMulti, Lua, LuaString, MultiValue, RegistryKey, Table,
    Thread, Value, ffi,
};

const SUPPORT: &str = "fino.scoped_call";
/// The debug name of the C function that raises, and its line in a traceback.
const FRAME: &CStr = c"fino scoped call";
const FRAME_LINE: &str = "\n\t[C]: in function 'fino scoped call'";
/// The Luau function around each native function, and its line in a traceback.
/// A C function here would use up one of the nested C calls that Luau allows.
const WRAPPER: &str = "local native, finish = ...
return function(...)
    return finish(native(...))
end";
const WRAPPER_NAME: &str = "=fino scoped call";
const WRAPPER_LINE: &str = "\n\tfino scoped call:3: in function <fino scoped call:2>";

/// The errors mlua would report for a raised value: the latest one, and at most
/// one from before the script or the standard library raised the value again.
#[derive(Clone, Debug)]
struct Report {
    latest: Error,
    earlier: Option<Error>,
}

/// A raised Luau value that is not a string.
#[derive(Debug)]
struct Raised {
    value: RegistryKey,
    report: Report,
}

impl fmt::Display for Raised {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.report.latest.fmt(f)?;
        match &self.report.earlier {
            Some(earlier) => write!(f, "\nearlier error with this value:\n{earlier}"),
            None => Ok(()),
        }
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
    values.push_front(support.raw_get("store")?);
    let (status, mut results) = protected_call(lua, &support.raw_get("buffer")?, values)?;
    if status == ffi::LUA_OK {
        return R::from_lua_multi(results, lua);
    }
    Err(match results.pop_front() {
        Some(Value::Error(error)) => without_frames(*error),
        // The handler puts every other value that is not a string in a table.
        Some(Value::Table(failure)) => raised(lua, &support, &failure)?,
        Some(Value::String(text)) => {
            let text = without_frame_lines(&text.to_string_lossy());
            if status == ffi::LUA_ERRMEM {
                Error::MemoryError(text)
            } else {
                Error::RuntimeError(text)
            }
        }
        // mlua gives nil for a panic that it has already resumed.
        _ => Error::PreviouslyResumedPanic,
    })
}

/// Call the third value with the values after it. The first one is `store` and
/// the second one the message handler. Return the status and the results.
///
/// `Function::call` would run the callback one C call deeper than mlua does,
/// because the message handler has to be ours. A panic in the callback resumes
/// here, when mlua reads the results.
fn protected_call(
    lua: &Lua,
    buffer: &Thread,
    mut values: MultiValue,
) -> mlua::Result<(c_int, MultiValue)> {
    let count = c_int::try_from(values.len()).map_err(|_| Error::StackError)?;
    values.push_front(Value::Thread(buffer.clone()));
    let mut state = ptr::null_mut();
    let mut stack = ptr::null_mut();
    // SAFETY: `buffer` is a thread that never runs. It holds values only while
    // they move between mlua and the running stack, and no script runs then.
    // The state that `exec_raw` passes is the running one, and it stays so until
    // this function returns. The stack is back at `top` on every path. The two
    // calls are protected, and `lua_checkstack` reports a failure as zero.
    unsafe {
        lua.exec_raw::<()>(values, |current| {
            let buffer = ffi::lua_tothread(current, 1);
            ffi::lua_settop(buffer, 0);
            if ffi::lua_checkstack(buffer, count) != 0 {
                ffi::lua_xmove(current, buffer, count);
                (state, stack) = (current, buffer);
            }
            ffi::lua_settop(current, 0);
        })?;
        if state.is_null() {
            return Err(Error::StackError);
        }
        let top = ffi::lua_gettop(state);
        if ffi::lua_checkstack(state, count) == 0 {
            ffi::lua_settop(stack, 0);
            return Err(Error::StackError);
        }
        ffi::lua_xmove(stack, state, count);
        let status = ffi::lua_pcall(state, count - 3, ffi::LUA_MULTRET, top + 2);
        ffi::lua_remove(state, top + 2);
        let results = ffi::lua_gettop(state) - top - 1;
        let stored = ffi::lua_pcall(state, results, 0, 0);
        if stored != ffi::LUA_OK {
            ffi::lua_settop(state, top);
            return Err(if stored == ffi::LUA_ERRMEM {
                Error::MemoryError("not enough memory".to_owned())
            } else {
                Error::StackError
            });
        }
        let results = lua.exec_raw(buffer, |current| {
            let buffer = ffi::lua_tothread(current, 1);
            let count = ffi::lua_gettop(buffer);
            ffi::luaL_checkstack(current, count, c"too many callback results".as_ptr());
            ffi::lua_xmove(buffer, current, count);
            ffi::lua_remove(current, 1);
        })?;
        Ok((status, results))
    }
}

/// Build the error for a value that [`describe`] stored in a table.
fn raised(lua: &Lua, support: &Table, failure: &Table) -> mlua::Result<Error> {
    let value: Value = failure.raw_get(1)?;
    let origin = match origins(support)?.raw_get(origin_key(&value))? {
        Value::Table(origin) => Some(Report {
            latest: origin.raw_get(1)?,
            earlier: origin.raw_get(2)?,
        }),
        _ => None,
    };
    let report = match origin {
        // The value passes through a second native function on its way out.
        Some(origin) if failure.raw_get(3)? => origin,
        origin => {
            // A failing `__tostring` must not replace the value.
            let text = value
                .to_string()
                .unwrap_or_else(|_| format!("{} value", value.type_name()));
            let traceback: LuaString = failure.raw_get(2)?;
            let traceback = without_frame_lines(&traceback.to_string_lossy());
            let in_stdlib: bool = failure.raw_get(4)?;
            Report {
                latest: Error::RuntimeError(format!("{text}\n{traceback}")),
                // `task.scope` catches a value and raises it again. The error
                // before that names the line in the script.
                earlier: origin.filter(|_| has_identity(&value)).map(|origin| {
                    match origin.earlier {
                        Some(earlier) if in_stdlib => earlier,
                        _ => origin.latest,
                    }
                }),
            }
        }
    };
    Ok(Error::external(Raised {
        value: lua.create_registry_value(value)?,
        report,
    }))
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
    let support = support(lua)?;
    support
        .raw_get::<Function>("wrap")?
        .call((native, support.raw_get::<Function>("finish")?))
}

/// Turn a result into the values that [`finish`] expects: true and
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
            let report = raised.report.clone();
            let origin = lua.create_table()?;
            origin.raw_set(1, wrap(report.latest))?;
            origin.raw_set(2, report.earlier)?;
            origins(&support)?.raw_set(origin_key(&value), origin)?;
            value
        }
        None => wrap(error),
    };
    (false, value).into_lua_multi(lua)
}

/// Per-VM functions and tables. `origins` maps a value raised by a native
/// function to its report, because raising it again loses that stack.
fn support(lua: &Lua) -> mlua::Result<Table> {
    if let Some(support) = lua.named_registry_value::<Option<Table>>(SUPPORT)? {
        return Ok(support);
    }
    let support = lua.create_table()?;
    let weak = lua.create_table_from([("__mode", "k")])?;
    let origins = lua.create_table()?;
    origins.set_metatable(Some(weak))?;
    support.raw_set("origins", origins)?;
    let wrap = lua.load(WRAPPER).set_name(WRAPPER_NAME).into_function()?;
    support.raw_set("wrap", wrap)?;
    let sample = Value::Error(Box::new(Error::runtime("sample")));
    // SAFETY: the C functions own their upvalues and follow the stack contract
    // of a Lua C function. Every value stays on the stack until it is returned.
    let (finish, handler, store, buffer): (Function, Function, Function, Thread) = unsafe {
        lua.exec_raw(sample, |state| {
            ffi::lua_getmetatable(state, 1);
            ffi::lua_replace(state, 1);
            ffi::lua_pushcfunctiond(state, finish, FRAME.as_ptr());
            ffi::lua_pushvalue(state, 1);
            ffi::lua_pushvalue(state, 2);
            ffi::lua_pushcclosure(state, describe, 2);
            ffi::lua_newthread(state);
            ffi::lua_pushvalue(state, 4);
            ffi::lua_pushcclosure(state, store, 1);
            ffi::lua_insert(state, 4);
            ffi::lua_remove(state, 1);
        })?
    };
    support.raw_set("finish", finish)?;
    support.raw_set("handler", handler)?;
    support.raw_set("store", store)?;
    support.raw_set("buffer", buffer)?;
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

/// The traceback mlua would add in the running native function.
fn traceback(lua: &Lua) -> mlua::Result<String> {
    Ok(without_frame_lines(
        &lua.traceback(None, 0)?.to_string_lossy(),
    ))
}

fn without_frame_lines(text: &str) -> String {
    text.replace(FRAME_LINE, "").replace(WRAPPER_LINE, "")
}

/// Remove this module's frames from the tracebacks that mlua made.
fn without_frames(error: Error) -> Error {
    match error {
        Error::RuntimeError(text) => Error::RuntimeError(without_frame_lines(&text)),
        Error::CallbackError { traceback, cause } => Error::CallbackError {
            traceback: without_frame_lines(&traceback),
            cause: without_frames(Arc::unwrap_or_clone(cause)).into(),
        },
        error => error,
    }
}

/// Message handler. It runs on the stack that raised the value. A string gets
/// its traceback, as in mlua. A mlua error or panic stays as it is. For any
/// other value it returns a table: the value, the traceback, whether [`finish`]
/// raised it, and whether the standard library did.
///
/// It calls nothing that a script controls, so it cannot fail on its behalf.
unsafe extern "C-unwind" fn describe(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: `support` stores the metatable of mlua's errors and `finish` as
    // upvalues. No Rust value with a destructor is live while Luau can raise.
    unsafe {
        if ffi::lua_getmetatable(state, 1) != 0 {
            if ffi::lua_rawequal(state, -1, ffi::lua_upvalueindex(1)) != 0 {
                ffi::lua_settop(state, 1);
                return 1;
            }
            ffi::lua_settop(state, 1);
        }
        if ffi::lua_type(state, 1) == ffi::LUA_TSTRING {
            if ffi::lua_checkstack(state, ffi::LUA_TRACEBACK_STACK) != 0 {
                ffi::luaL_traceback(state, state, ffi::lua_tostring(state, 1), 0);
            }
            return 1;
        }
        ffi::lua_createtable(state, 4, 0);
        ffi::lua_pushvalue(state, 1);
        ffi::lua_rawseti(state, 2, 1);
        if ffi::lua_checkstack(state, ffi::LUA_TRACEBACK_STACK) != 0 {
            ffi::luaL_traceback(state, state, ptr::null(), 0);
        } else {
            ffi::lua_pushstring(state, c"stack traceback: not available".as_ptr());
        }
        ffi::lua_rawseti(state, 2, 2);
        // Level 0 is this function. Level 1 is `finish`, or `error`.
        let mut frame: ffi::lua_Debug = std::mem::zeroed();
        let finished = ffi::lua_getinfo(state, 1, c"f".as_ptr(), &mut frame) != 0
            && ffi::lua_rawequal(state, -1, ffi::lua_upvalueindex(2)) != 0;
        ffi::lua_pushboolean(state, finished.into());
        ffi::lua_rawseti(state, 2, 3);
        let in_stdlib = ffi::lua_getinfo(state, 2, c"s".as_ptr(), &mut frame) != 0
            && CStr::from_ptr(frame.short_src)
                .to_bytes()
                .starts_with(b"@fino/");
        ffi::lua_pushboolean(state, in_stdlib.into());
        ffi::lua_rawseti(state, 2, 4);
        ffi::lua_settop(state, 2);
        1
    }
}

/// Move the arguments to the thread in the upvalue.
unsafe extern "C-unwind" fn store(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: `support` stores the thread, which never runs.
    unsafe {
        let count = ffi::lua_gettop(state);
        let buffer = ffi::lua_tothread(state, ffi::lua_upvalueindex(1));
        if ffi::lua_checkstack(buffer, count) == 0 {
            ffi::luaL_checkstack(state, c_int::MAX, c"too many callback results".as_ptr());
        }
        ffi::lua_xmove(state, buffer, count);
        0
    }
}

/// Return the values after a true one, or raise the value after a false one.
unsafe extern "C-unwind" fn finish(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: the wrapper passes the results of [`settle`].
    unsafe {
        if ffi::lua_toboolean(state, 1) == 0 {
            ffi::lua_settop(state, 2);
            ffi::lua_error(state);
        }
        ffi::lua_gettop(state) - 1
    }
}
