//! The listener's per-request operations as plain Luau C functions.
//!
//! A request costs four host calls: take it, begin the response, write the
//! body and finish. Through mlua's checked calls those cost more than parsing
//! the request and writing the response, so `@fino/http` reaches them here.
//!
//! These functions never report a provider error. When a call is not the
//! plain successful case they decline, and `@fino/http` repeats it through
//! the checked function, which decides and raises the typed error.
//!
//! Luau raises errors by unwinding. No function here catches an unwind, and
//! the only values with destructors that are live across a raising call are
//! `RefCell` borrows, which unwinding releases.

use std::{
    ffi::{CStr, c_int},
    rc::Rc,
    slice,
    sync::atomic::{AtomicU8, Ordering},
};

use hyper::StatusCode;
use mlua::{Function, Lua, ffi};

use super::{Guard, Lines, Server, Written};

// The upvalues of every function here, after the server. Luau interns a
// string each time it is given as text, which costs more than the table
// access it is for, so the two keys of a header row are kept as values. So
// is a row to copy, which is cheaper than building one key by key.
const NAME: c_int = ffi::lua_upvalueindex(2);
const VALUE: c_int = ffi::lua_upvalueindex(3);
const ROW: c_int = ffi::lua_upvalueindex(4);

// Luau keeps a table's read-only flag in this byte of the table's header:
// three bytes that every collected object starts with, then `tmcache`, then
// `readonly`. [`flag_is_ours`] checks that against the running VM.
const READONLY_BYTE: usize = 4;
const UNTESTED: u8 = 0;
const USABLE: u8 = 1;
const UNUSABLE: u8 = 2;
static READONLY_FLAG: AtomicU8 = AtomicU8::new(UNTESTED);

/// Whether a table's read-only flag is where [`READONLY_BYTE`] says.
///
/// One table is frozen through Luau and its byte read back, and another has
/// the byte set and is then asked through Luau whether it is frozen. A VM
/// that lays tables out differently fails one of the two, and `seal` then
/// freezes through Luau.
fn flag_is_ours(lua: &Lua) -> bool {
    match READONLY_FLAG.load(Ordering::Relaxed) {
        UNTESTED => {}
        known => return known == USABLE,
    }
    // SAFETY: the closure leaves the stack as it found it and uses three
    // slots. A table's address is that of its header, which is longer than
    // five bytes in every Luau, so the reads and the write stay inside it.
    let usable = unsafe {
        lua.exec_raw::<()>((), |state| {
            let table = |state| {
                ffi::lua_createtable(state, 0, 1);
                ffi::lua_pushboolean(state, 1);
                ffi::lua_rawsetfield(state, -2, c"field".as_ptr());
                ffi::lua_topointer(state, -1).cast::<u8>().cast_mut()
            };
            let frozen = table(state);
            let before = *frozen.add(READONLY_BYTE);
            ffi::lua_setreadonly(state, -1, 1);
            let after = *frozen.add(READONLY_BYTE);
            let marked = table(state);
            let unmarked = ffi::lua_getreadonly(state, -1);
            *marked.add(READONLY_BYTE) |= 1;
            let reported = ffi::lua_getreadonly(state, -1);
            ffi::lua_pop(state, 2);
            let usable = before == 0 && after == 1 && unmarked == 0 && reported == 1;
            READONLY_FLAG.store(if usable { USABLE } else { UNUSABLE }, Ordering::Relaxed);
        })
        .is_ok()
    };
    usable && READONLY_FLAG.load(Ordering::Relaxed) == USABLE
}

/// `seal(table) -> table` freezes a table that `@fino/http` has just built.
///
/// `table.freeze` also looks the table up under each of Luau's metamethod
/// names, so that a frozen metatable answers faster. For the two small
/// tables of an exchange that costs more than building them, and they are
/// not metatables. `seal` sets the flag and nothing else.
unsafe extern "C-unwind" fn seal(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: Luau calls this with its arguments on the stack. The flag byte
    // is written only after `flag_is_ours` found it in this VM's tables.
    unsafe {
        // A table with a metatable is not one of ours. `table.freeze`
        // refuses a protected one, so that case is left to it.
        if ffi::lua_type(state, 1) != ffi::LUA_TTABLE || ffi::lua_getmetatable(state, 1) != 0 {
            push_bytes(state, b"@fino/http: invalid: seal needs a plain table");
            ffi::lua_error(state);
        }
        if READONLY_FLAG.load(Ordering::Relaxed) == USABLE {
            *ffi::lua_topointer(state, 1)
                .cast::<u8>()
                .cast_mut()
                .add(READONLY_BYTE) |= 1;
        } else {
            ffi::lua_setreadonly(state, 1, 1);
        }
        ffi::lua_settop(state, 1);
        1
    }
}

/// The `seal` function for a listener's direct table.
pub(super) fn sealer(lua: &Lua) -> mlua::Result<Function> {
    flag_is_ours(lua);
    // SAFETY: `seal` follows the Luau C function protocol.
    unsafe { lua.create_c_function(seal) }
}

/// Wrap `entry` in a closure that keeps `server` alive.
pub(super) fn function(
    lua: &Lua,
    server: &Rc<Server>,
    entry: ffi::lua_CFunction,
    name: &'static CStr,
) -> mlua::Result<Function> {
    // SAFETY: the closure leaves exactly one value, the new function, on the
    // stack mlua gave it, which has room for the six values used here. The
    // first upvalue is a userdata that owns an `Rc<Server>` and drops it when
    // the function is collected. The others are described at `NAME`.
    unsafe {
        lua.exec_raw((), |state| {
            ffi::lua_newuserdata_t(state, server.clone());
            ffi::lua_pushliteral(state, c"name");
            ffi::lua_pushliteral(state, c"value");
            ffi::lua_createtable(state, 0, 2);
            for key in [-3, -3] {
                // `{name = "", value = ""}`, in the order `take` fills it.
                ffi::lua_pushvalue(state, key);
                ffi::lua_pushliteral(state, c"");
                ffi::lua_rawset(state, -3);
            }
            ffi::lua_pushcclosurek(state, entry, name.as_ptr(), 4, None);
        })
    }
}

/// The server behind the running function.
///
/// # Safety
///
/// `state` must be executing a closure made by [`function`]. Its upvalue
/// keeps the server alive for the call, which bounds the returned borrow.
unsafe fn server<'a>(state: *mut ffi::lua_State) -> &'a Rc<Server> {
    // SAFETY: `function` stored an `Rc<Server>` as the closure's only upvalue.
    unsafe { &*ffi::lua_touserdata(state, ffi::lua_upvalueindex(1)).cast::<Rc<Server>>() }
}

unsafe fn push_bytes(state: *mut ffi::lua_State, bytes: &[u8]) {
    // SAFETY: Luau copies `bytes` before the call returns. A slice's pointer
    // is never null, and Luau reads nothing through it for an empty one.
    unsafe { ffi::lua_pushlstring_(state, bytes.as_ptr().cast(), bytes.len()) };
}

/// The string at `index`, or `None` for any other type. The slice is valid
/// while the value stays on the stack.
unsafe fn string<'a>(state: *mut ffi::lua_State, index: c_int) -> Option<&'a [u8]> {
    // SAFETY: `lua_tolstring` returns the string's own bytes when the value
    // is a string, and the type check rules out an in-place conversion.
    unsafe {
        if ffi::lua_type(state, index) != ffi::LUA_TSTRING {
            return None;
        }
        let mut length = 0;
        let data = ffi::lua_tolstring(state, index, &mut length);
        Some(slice::from_raw_parts(data.cast(), length))
    }
}

/// The non-negative integer at `index`.
unsafe fn integer(state: *mut ffi::lua_State, index: c_int) -> Option<u64> {
    // SAFETY: reading a stack value has no preconditions beyond a live state.
    let number = unsafe {
        if ffi::lua_type(state, index) != ffi::LUA_TNUMBER {
            return None;
        }
        ffi::lua_tonumberx(state, index, std::ptr::null_mut())
    };
    // Exchange ids stay below 2^53, where every integer is exact.
    ((0.0..9_007_199_254_740_992.0).contains(&number) && number.fract() == 0.0)
        .then_some(number as u64)
}

/// `take() -> id, method, target, headers, body, guard`
///
/// Returns nothing when no request is queued, and `false` when the checked
/// `poll_accept` must look instead: the listener closed or failed.
pub(super) unsafe extern "C-unwind" fn take(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: Luau calls this as a closure from `function`, with room for
    // twenty stack values. At most ten are live at once.
    unsafe {
        let server = server(state);
        let Ok(mut borrowed) = server.state.try_borrow_mut() else {
            ffi::lua_pushboolean(state, 0);
            return 1;
        };
        // Clear before looking, so a request queued afterwards is not missed.
        server.accept.clear();
        let inner = &mut *borrowed;
        server.reap(inner);
        let Some(slot) = inner.front() else {
            if server.check(inner).is_ok() {
                return 0;
            }
            ffi::lua_pushboolean(state, 0);
            return 1;
        };
        let id = inner.next_id(slot);
        let Some(connection) = inner.connections[slot].as_ref() else {
            return 0;
        };
        let request = &connection.input[connection.start..];
        let head = &connection.head;
        ffi::lua_pushnumber(state, id as f64);
        push_bytes(state, head.method(request));
        push_bytes(state, head.target(request));
        ffi::lua_createtable(state, head.fields.len() as c_int, 0);
        for (index, (name, value)) in head.fields(request).enumerate() {
            ffi::lua_clonetable(state, ROW);
            ffi::lua_pushvalue(state, NAME);
            push_bytes(state, name);
            ffi::lua_rawset(state, -3);
            ffi::lua_pushvalue(state, VALUE);
            push_bytes(state, value);
            ffi::lua_rawset(state, -3);
            ffi::lua_rawseti_(state, -2, index as c_int + 1);
        }
        push_bytes(state, connection.body.bytes(request));
        ffi::lua_newuserdata_t(
            state,
            Guard {
                server: server.clone(),
                id,
            },
        );
        // Nothing below raises, so Luau receives the whole exchange or the
        // request stays queued.
        server.hand_over(inner, slot, id);
        6
    }
}

/// Append the handler's fields from the table at `index`. Returns false for
/// anything the checked path should judge.
unsafe fn fields(state: *mut ffi::lua_State, index: c_int, out: &mut Lines) -> bool {
    // SAFETY: `index` is an absolute stack index. Each iteration pushes a key,
    // a row and one field at a time, and pops them before the next.
    unsafe {
        match ffi::lua_type(state, index) {
            ffi::LUA_TNIL | ffi::LUA_TNONE => return true,
            ffi::LUA_TTABLE => {}
            _ => return false,
        }
        let mut count = 0.0;
        let mut iter = 0;
        loop {
            iter = ffi::lua_rawiter(state, index, iter);
            if iter < 0 {
                return true;
            }
            // A dense array yields the keys 1, 2, 3 and so on in order.
            count += 1.0;
            let mut complete = ffi::lua_type(state, -2) == ffi::LUA_TNUMBER
                && ffi::lua_tonumberx(state, -2, std::ptr::null_mut()) == count
                && ffi::lua_type(state, -1) == ffi::LUA_TTABLE;
            if complete {
                ffi::lua_pushvalue(state, NAME);
                ffi::lua_rawget(state, -2);
                ffi::lua_pushvalue(state, VALUE);
                ffi::lua_rawget(state, -3);
                complete = match (string(state, -2), string(state, -1)) {
                    (Some(name), Some(value)) => out.push(name, value),
                    _ => false,
                };
                ffi::lua_pop(state, 2);
            }
            ffi::lua_pop(state, 2);
            if !complete {
                return false;
            }
        }
    }
}

/// `begin(id, status, headers) -> boolean`
///
/// Starts the response and returns true. Returns false, with nothing
/// changed, when the checked `respond` should run instead.
pub(super) unsafe extern "C-unwind" fn begin(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: Luau calls this as a closure from `function`. Missing arguments
    // read as `LUA_TNONE`, which every check below rejects or treats as nil.
    unsafe {
        let server = server(state);
        let begun = (|| {
            let id = integer(state, 1)?;
            let status = integer(state, 2).filter(|status| (200..=599).contains(status))?;
            let status = StatusCode::from_u16(status as u16).ok()?;
            // Render the field lines before the response is touched, so a
            // refused field or an error raised while reading the table
            // leaves the exchange as it was.
            let mut lines = server.lines.take();
            lines.clear();
            let begun = fields(state, 3, &mut lines)
                && server
                    .state
                    .try_borrow_mut()
                    .is_ok_and(|mut borrowed| server.start(&mut borrowed, id, status, &lines));
            server.lines.set(lines);
            begun.then_some(())
        })();
        ffi::lua_pushboolean(state, begun.is_some().into());
        1
    }
}

/// `write(id, data, offset) -> number?`
///
/// Returns how many bytes after `offset` the response accepted, zero while
/// it is full, and nil once it is closed.
pub(super) unsafe extern "C-unwind" fn write(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: Luau calls this as a closure from `function`. The data slice is
    // an argument, which stays on the stack for the whole call.
    unsafe {
        let server = server(state);
        let tail = match (integer(state, 1), string(state, 2), integer(state, 3)) {
            (Some(id), Some(data), Some(offset)) => {
                data.get(offset as usize..).map(|tail| (id, tail))
            }
            _ => None,
        };
        let Some((id, tail)) = tail else {
            push_bytes(
                state,
                b"@fino/http: invalid: body write needs an id, data and an offset",
            );
            ffi::lua_error(state);
        };
        match server.write(id, tail) {
            Written::Accepted(count) => ffi::lua_pushnumber(state, count as f64),
            Written::Full => ffi::lua_pushnumber(state, 0.0),
            Written::Closed => ffi::lua_pushnil(state),
        }
        1
    }
}

/// `finish(id)` ends the response body.
pub(super) unsafe extern "C-unwind" fn finish(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: Luau calls this as a closure from `function`.
    unsafe {
        if let Some(id) = integer(state, 1) {
            server(state).finish(id);
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_freezes_a_plain_table_through_the_flag() -> mlua::Result<()> {
        let lua = Lua::new();
        let seal = sealer(&lua)?;
        // If this fails after a Luau upgrade, tables are laid out differently
        // and every exchange pays for `table.freeze` again.
        assert_eq!(READONLY_FLAG.load(Ordering::Relaxed), USABLE);
        lua.load(
            r#"
local seal = ...
local exchange = {method = "GET", target = "/", respond = function() end}
assert(seal(exchange) == exchange and table.isfrozen(exchange))
assert(exchange.method == "GET" and exchange.target == "/")
local ok, reason = pcall(function()
    exchange.method = "PUT"
end)
assert(not ok and string.find(tostring(reason), "readonly", 1, true), reason)
ok = pcall(rawset, exchange, "more", 1)
assert(not ok and exchange.more == nil)
ok = pcall(table.clear, exchange)
assert(not ok and exchange.method == "GET")
-- A frozen table stays frozen, and a copy of it is an ordinary table.
assert(seal(exchange) == exchange)
local copy = table.clone(exchange)
copy.method = "PUT"
assert(not table.isfrozen(copy) and exchange.method == "GET")
-- A frozen table still works as a metatable.
local object = setmetatable({}, seal({__index = {answer = 42}}))
assert(object.answer == 42)

for _, value in {setmetatable({}, {}), setmetatable({}, {__metatable = "locked"}), 1, "text"} :: {any} do
    local sealed, why = pcall(seal, value)
    assert(not sealed and string.find(tostring(why), "seal needs a plain table", 1, true), why)
    assert(type(value) ~= "table" or not table.isfrozen(value))
end
"#,
        )
        .call::<()>(seal)
    }
}
