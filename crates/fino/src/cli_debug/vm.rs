use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    ffi::CStr,
    ptr,
};

use fino::mlua::{self, Function, IntoLuaMulti, Lua, Thread, Value, ffi};
use serde::Serialize;
use serde_json::json;

use super::wire::Wire;

struct SkippedBreakpoints {
    wire: Wire,
    // A loop or sort can hit the same installed line many times.
    sources_by_line: BTreeMap<i32, BTreeSet<String>>,
}

pub(super) fn report_skipped_breakpoints(lua: &Lua, wire: Wire) {
    lua.set_app_data(SkippedBreakpoints {
        wire,
        sources_by_line: BTreeMap::new(),
    });
}

impl SkippedBreakpoints {
    fn report(&mut self, path: &str, line: i32, reason: &str) {
        let sources = self.sources_by_line.entry(line).or_default();
        if !sources.contains(path) {
            sources.insert(path.to_owned());
            // This advisory cannot change the result of the debuggee's call.
            let _ = self.wire.event(
                "output",
                json!({
                    "category": "console", "source": {"path": path}, "line": line,
                    "output": format!("Skipped breakpoint at {path}:{line}: {reason}.\n"),
                }),
            );
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Local {
    name: String,
    value: String,
    #[serde(rename = "type")]
    ty: String,
    variables_reference: u32,
}

pub(super) struct Stop {
    pub source: String,
    pub name: String,
    pub line: i32,
    pub locals: Vec<Local>,
}

pub(super) enum Outcome {
    Stopped(Stop),
    Complete(Value),
    Failed(String),
}

thread_local! {
    static TARGET: Cell<*mut ffi::lua_State> = const { Cell::new(ptr::null_mut()) };
    static SKIP: Cell<bool> = const { Cell::new(false) };
    static STOP: Cell<Option<Stop>> = const { Cell::new(None) };
}

struct Resuming;

impl Drop for Resuming {
    fn drop(&mut self) {
        TARGET.set(ptr::null_mut());
        SKIP.set(false);
        STOP.take();
    }
}

unsafe fn label(pointer: *const std::ffi::c_char, fallback: &str) -> String {
    if pointer.is_null() {
        return fallback.to_owned();
    }
    // SAFETY: the hook reads NUL-terminated labels owned by the active VM.
    unsafe { CStr::from_ptr(pointer).to_string_lossy().into_owned() }
}

unsafe extern "C-unwind" fn on_break(state: *mut ffi::lua_State, frame: *mut ffi::lua_Debug) {
    let entry = matches!(TARGET.try_with(|target| target.get() == state), Ok(true));
    if entry && !matches!(SKIP.try_with(|skip| skip.replace(false)), Ok(false)) {
        return;
    }
    // SAFETY: Luau supplies the active frame and reserves LUA_MINSTACK slots
    // for the callback. The debug reads below do not run Luau or invoke
    // metamethods. Each local uses one stack slot, which we immediately pop.
    unsafe {
        let mut info: ffi::lua_Debug = std::mem::zeroed();
        if ffi::lua_getinfo(state, 0, c"sn".as_ptr(), &mut info) == 0 {
            return;
        }
        let skipped = if !entry {
            Some("execution is outside the debugged entry coroutine")
        } else if ffi::lua_isyieldable(state) == 0 {
            Some("the entry coroutine cannot yield here")
        } else {
            None
        };
        if let Some(reason) = skipped {
            // The hook only runs on this live mlua VM. Its chunk source is a
            // NUL-terminated VM string and is borrowed for this callback only.
            if !info.source.is_null()
                && let Some(mut notices) =
                    Lua::get_or_init_from_ptr(state).app_data_mut::<SkippedBreakpoints>()
            {
                let source = CStr::from_ptr(info.source).to_string_lossy();
                let path = source.strip_prefix('@').unwrap_or(&source);
                notices.report(path, (*frame).currentline, reason);
            }
            return;
        }
        let mut locals = Vec::new();
        for index in 1..=128 {
            let name = ffi::lua_getlocal(state, 0, index);
            if name.is_null() {
                break;
            }
            let ty = ffi::lua_type(state, -1);
            let value = match ty {
                ffi::LUA_TNIL => "nil".to_owned(),
                ffi::LUA_TBOOLEAN => (ffi::lua_toboolean(state, -1) != 0).to_string(),
                ffi::LUA_TNUMBER => ffi::lua_tonumber(state, -1).to_string(),
                ffi::LUA_TSTRING => {
                    let mut len = 0;
                    let bytes = ffi::lua_tolstring(state, -1, &mut len);
                    let bytes = std::slice::from_raw_parts(bytes.cast::<u8>(), len.min(4096));
                    let text = String::from_utf8_lossy(bytes);
                    if len > 4096 {
                        format!("{text}…")
                    } else {
                        text.into_owned()
                    }
                }
                _ => label(ffi::lua_typename(state, ty), "value"),
            };
            ffi::lua_pop(state, 1);
            locals.push(Local {
                name: label(name, "?"),
                value,
                ty: label(ffi::lua_typename(state, ty), "value"),
                variables_reference: 0,
            });
        }
        let stop = Stop {
            source: label(info.source, "<chunk>"),
            name: label(info.name, "<chunk>"),
            line: (*frame).currentline,
            locals,
        };
        // Retain the snapshot before breaking. After the callback, Luau
        // backs up the program counter so the instruction can be resumed.
        if STOP.try_with(|slot| slot.set(Some(stop))).is_ok() {
            ffi::lua_break(state);
        }
    }
}

pub(super) fn breakpoint(lua: &Lua, function: &Function, line: i32) -> mlua::Result<i32> {
    if function.info().what == "C" {
        return Err(mlua::Error::runtime("breakpoints require a Luau chunk"));
    }
    // SAFETY: a file load hook supplies the compiled Luau chunk from this VM.
    // The debugger owns the debug callback, and the closure captures only a line.
    unsafe {
        lua.exec_raw(function.clone(), |state| {
            let actual = ffi::lua_breakpoint(state, 1, line, 1);
            (*ffi::lua_callbacks(state)).debugbreak = Some(on_break);
            ffi::lua_pop(state, 1);
            ffi::lua_pushinteger(state, actual.into());
        })
    }
}

pub(super) fn resume(
    lua: &Lua,
    thread: &Thread,
    args: impl IntoLuaMulti,
    continuing: bool,
) -> mlua::Result<Outcome> {
    let _resuming = Resuming;
    TARGET.set(thread.state());
    SKIP.set(continuing);
    // SAFETY: exec_raw locks this VM. Its first stack slot roots the owned
    // coroutine. After checking capacity we move only the argument slots.
    // Only transfer a result or error once the coroutine has left LUA_BREAK.
    let (status, value): (i32, Value) = unsafe {
        lua.exec_raw((thread.clone(), args), |state| {
            let coroutine = ffi::lua_tothread(state, 1);
            let nargs = ffi::lua_gettop(state) - 1;
            let status = if ffi::lua_checkstack(coroutine, nargs) != 0 {
                ffi::lua_xmove(state, coroutine, nargs);
                ffi::lua_resume_(coroutine, state, nargs)
            } else {
                ffi::LUA_ERRMEM
            };
            ffi::lua_settop(state, 1);
            ffi::lua_pushinteger(state, status.into());
            if !matches!(status, ffi::LUA_BREAK | ffi::LUA_YIELD) && ffi::lua_gettop(coroutine) > 0
            {
                let index = if status == ffi::LUA_OK { 1 } else { -1 };
                ffi::lua_xpush(coroutine, state, index);
            } else {
                ffi::lua_pushnil(state);
            }
            ffi::lua_remove(state, 1);
        })?
    };
    Ok(match status {
        ffi::LUA_BREAK => Outcome::Stopped(
            STOP.take()
                .ok_or_else(|| mlua::Error::runtime("missing breakpoint snapshot"))?,
        ),
        ffi::LUA_OK => Outcome::Complete(value),
        ffi::LUA_YIELD => Outcome::Failed("entry coroutine yielded outside a breakpoint".into()),
        _ => Outcome::Failed(match value {
            Value::String(text) => text.to_string_lossy(),
            Value::Error(error) => error.to_string(),
            _ => format!("Luau exited with status {status}"),
        }),
    })
}
