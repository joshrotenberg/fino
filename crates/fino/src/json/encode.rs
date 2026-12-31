//! Luau values straight to JSON text, read off the raw Luau stack.
//!
//! Like the decoder, this writer only answers for values it fully accepts.
//! On anything else it declines, and the caller reruns the reference path,
//! which owns every error message and the order errors are found in. It needs
//! no cycle detection: a cycle runs into the depth limit and declines.
use std::{cmp::Ordering, os::raw::c_int};

use mlua::{Error, Lua, Table, Value, ffi};

use super::{
    MAX_BYTES, MAX_DEPTH,
    marks::{self, Slots},
    write_number,
};
use crate::InterruptHandle;

/// Values encoded between two cancellation checks.
const CHECK_INTERVAL: u32 = 4096;
/// Fields of one object that stay on the Luau stack until they are written.
/// Fetching the others again costs about as much as finding them.
const HELD_FIELDS: usize = 16;
/// Slot of the log that marks arrays.
const LOG: c_int = 1;

const UNICODE: u8 = b'u';

/// The escape letter serde_json writes after a backslash, or zero.
static ESCAPES: [u8; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 0x20 {
        table[byte] = UNICODE;
        byte += 1;
    }
    table[0x08] = b'b';
    table[0x09] = b't';
    table[0x0a] = b'n';
    table[0x0c] = b'f';
    table[0x0d] = b'r';
    table[b'"' as usize] = b'"';
    table[b'\\' as usize] = b'\\';
    table
};

/// Whether a byte is ASCII that serde_json writes as it is.
static PLAIN: [bool; 256] = {
    let mut table = [false; 256];
    let mut byte = 0;
    while byte < 0x80 {
        table[byte] = ESCAPES[byte] == 0;
        byte += 1;
    }
    table
};

/// A field of an object that waits for its turn in the order of the keys.
#[derive(Clone, Copy)]
struct Field {
    /// This settles most comparisons without reading the keys.
    prefix: u64,
    key: *const u8,
    length: usize,
    place: Place,
}

#[derive(Clone, Copy)]
enum Place {
    /// The stack slot of the field's value.
    Held(c_int),
    /// Raw iteration from here yields the field.
    Cursor(c_int),
}

/// The first eight bytes, padded with zeros, as a number that sorts as they do.
fn prefix(bytes: &[u8]) -> u64 {
    if let Some(head) = bytes.first_chunk() {
        return u64::from_be_bytes(*head);
    }
    let packed = bytes
        .iter()
        .fold(0, |sum, &byte| sum << 8 | u64::from(byte));
    // An empty key shifts by all 64 bits.
    packed.checked_shl(64 - 8 * bytes.len() as u32).unwrap_or(0)
}

impl Field {
    /// # Safety
    ///
    /// The string in `slot` must outlive the field.
    unsafe fn new(state: *mut ffi::lua_State, slot: c_int, place: Place) -> Self {
        let mut length = 0;
        // SAFETY: the slot holds a string, which lives as long as the field.
        let (key, bytes) = unsafe {
            let key = ffi::lua_tolstring(state, slot, &mut length).cast::<u8>();
            (key, std::slice::from_raw_parts(key, length))
        };
        Self {
            prefix: prefix(bytes),
            key,
            length,
            place,
        }
    }

    /// # Safety
    ///
    /// The strings of both fields must be alive.
    unsafe fn order(&self, other: &Self) -> Ordering {
        self.prefix
            .cmp(&other.prefix)
            // SAFETY: the caller keeps both strings alive.
            .then_with(|| unsafe { self.bytes().cmp(other.bytes()) })
    }

    /// # Safety
    ///
    /// The string must be alive for as long as the result is in use.
    unsafe fn bytes<'a>(&self) -> &'a [u8] {
        // SAFETY: `new` read both parts from the string.
        unsafe { std::slice::from_raw_parts(self.key, self.length) }
    }
}

struct Encoder<'a> {
    marks: &'a mut Slots,
    /// The fields of the objects being written, outermost object first.
    fields: Vec<Field>,
    /// Bytes that `fields` add to the output at the least.
    pending: usize,
    out: Vec<u8>,
    until_check: u32,
    interrupted: Option<Error>,
}

/// Encode `value`. `None` means the reference path must decide.
pub(super) fn encode(
    lua: &Lua,
    holder: &Table,
    marks: &mut Slots,
    value: &Value,
) -> mlua::Result<Option<Vec<u8>>> {
    let mut encoder = Encoder {
        marks,
        fields: Vec::new(),
        pending: 0,
        out: Vec::new(),
        until_check: CHECK_INTERVAL,
        interrupted: None,
    };
    let mut accepted = false;
    // SAFETY: exec_raw locks this VM and runs the closure in a protected call
    // whose stack holds the marks and the value. The closure owns
    // nothing that needs dropping: the output lives in `encoder`, outside the
    // call. It only reads: raw gets and raw iteration run no metamethods, and
    // `lua_tolstring` is only applied to strings, so nothing is converted in
    // place. Every index addresses a slot pushed by raw iteration below the
    // room reserved with `lua_checkstack`, here and in `object`.
    unsafe {
        lua.exec_raw::<()>((holder, value), |state| {
            marks::open(state);
            // Each nesting level holds one key and one value.
            accepted = ffi::lua_checkstack(state, 2 * MAX_DEPTH as c_int + 8) != 0
                && encoder.value(state, 2, 0);
            ffi::lua_settop(state, 0);
        })
    }?;
    if let Some(error) = encoder.interrupted {
        return Err(error);
    }
    Ok(accepted.then_some(encoder.out))
}

impl Encoder<'_> {
    /// Whether encoding may go on. It asks for a cancellation now and then.
    fn proceed(&mut self) -> bool {
        self.until_check -= 1;
        if self.until_check == 0 {
            self.until_check = CHECK_INTERVAL;
            if let Err(error) = InterruptHandle::check_active() {
                self.interrupted = Some(error);
                return false;
            }
        }
        true
    }

    unsafe fn value(&mut self, state: *mut ffi::lua_State, slot: c_int, depth: usize) -> bool {
        if !self.proceed() {
            return false;
        }
        // SAFETY: see `encode`.
        unsafe {
            match ffi::lua_type(state, slot) {
                ffi::LUA_TSTRING => return self.string(state, slot),
                ffi::LUA_TNUMBER => {
                    if !self.number(ffi::lua_tonumber(state, slot)) {
                        return false;
                    }
                }
                ffi::LUA_TBOOLEAN => {
                    self.out
                        .extend_from_slice(if ffi::lua_toboolean(state, slot) != 0 {
                            b"true"
                        } else {
                            b"false"
                        })
                }
                ffi::LUA_TLIGHTUSERDATA if ffi::lua_tolightuserdata(state, slot).is_null() => {
                    self.out.extend_from_slice(b"null");
                }
                ffi::LUA_TTABLE => return self.table(state, slot, depth),
                _ => return false,
            }
        }
        self.out.len() <= MAX_BYTES
    }

    fn number(&mut self, number: f64) -> bool {
        if !number.is_finite() {
            return false;
        }
        // serde_json's own writers keep the digits identical to the
        // reference path. Writing to a vector cannot fail.
        write_number(number, &mut serde_json::Serializer::new(&mut self.out)).is_ok()
    }

    unsafe fn string(&mut self, state: *mut ffi::lua_State, slot: c_int) -> bool {
        let mut length = 0;
        // SAFETY: see `encode`. The slot holds a string, which the stack
        // keeps alive while its bytes are read.
        let bytes = unsafe {
            let data = ffi::lua_tolstring(state, slot, &mut length);
            std::slice::from_raw_parts(data.cast::<u8>(), length)
        };
        self.text(bytes)
    }

    fn text(&mut self, bytes: &[u8]) -> bool {
        let length = bytes.len();
        if length > MAX_BYTES - self.out.len().min(MAX_BYTES) {
            return false;
        }
        self.out.reserve(length + 2);
        self.out.push(b'"');
        // Most strings, and nearly all keys, need neither escapes nor a
        // UTF-8 check.
        if bytes.iter().all(|&byte| PLAIN[usize::from(byte)]) {
            self.out.extend_from_slice(bytes);
            self.out.push(b'"');
            return self.out.len() <= MAX_BYTES;
        }
        if std::str::from_utf8(bytes).is_err() {
            return false;
        }
        let mut written = 0;
        for (index, &byte) in bytes.iter().enumerate() {
            let escape = ESCAPES[byte as usize];
            if escape == 0 {
                continue;
            }
            self.out.extend_from_slice(&bytes[written..index]);
            if escape == UNICODE {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                let high = HEX[usize::from(byte >> 4)];
                let low = HEX[usize::from(byte & 0xf)];
                self.out
                    .extend_from_slice(&[b'\\', b'u', b'0', b'0', high, low]);
            } else {
                self.out.extend_from_slice(&[b'\\', escape]);
            }
            written = index + 1;
        }
        self.out.extend_from_slice(&bytes[written..]);
        self.out.push(b'"');
        self.out.len() <= MAX_BYTES
    }

    unsafe fn table(&mut self, state: *mut ffi::lua_State, table: c_int, depth: usize) -> bool {
        if depth >= MAX_DEPTH {
            return false;
        }
        // SAFETY: see `encode`. Raw iteration pushes a key and a value, which
        // `lua_settop` removes before the next step.
        unsafe {
            // Held fields may lie between the table and the top.
            let top = ffi::lua_gettop(state);
            let (key, value) = (top + 1, top + 2);
            let mut cursor = ffi::lua_rawiter(state, table, 0);
            if cursor < 0 {
                let marked = self.marked(state, table);
                self.out
                    .extend_from_slice(if marked { b"[]" } else { b"{}" });
                return true;
            }
            match ffi::lua_type(state, key) {
                ffi::LUA_TSTRING => {
                    // A marked array that gained fields is an error.
                    if self.marked(state, table) {
                        return false;
                    }
                    return self.object(state, table, depth, cursor);
                }
                ffi::LUA_TNUMBER => {
                    // Elements normally arrive in order from the array part.
                    let start = self.out.len();
                    let mut index = 1.0;
                    self.out.push(b'[');
                    loop {
                        if ffi::lua_tonumber(state, key) != index {
                            self.out.truncate(start);
                            ffi::lua_settop(state, top);
                            return self.unordered_array(state, table, depth);
                        }
                        if !self.value(state, value, depth + 1) {
                            return false;
                        }
                        ffi::lua_settop(state, top);
                        cursor = ffi::lua_rawiter(state, table, cursor);
                        if cursor < 0 {
                            break;
                        }
                        if ffi::lua_type(state, key) != ffi::LUA_TNUMBER {
                            return false;
                        }
                        self.out.push(b',');
                        index += 1.0;
                    }
                    self.out.push(b']');
                }
                _ => return false,
            }
        }
        self.out.len() <= MAX_BYTES
    }

    /// An object with its keys in the order of their bytes. `cursor` is where
    /// raw iteration stands, with the first field on the stack.
    unsafe fn object(
        &mut self,
        state: *mut ffi::lua_State,
        table: c_int,
        depth: usize,
        mut cursor: c_int,
    ) -> bool {
        let (first, pending) = (self.fields.len(), self.pending);
        // SAFETY: see `encode`. Nothing writes to the table, so it keeps the
        // key strings alive and a cursor keeps its field.
        unsafe {
            // The held fields must not use up the room for the levels below.
            let room = 2 * (HELD_FIELDS + MAX_DEPTH) as c_int + 8;
            if ffi::lua_checkstack(state, room) == 0 {
                return false;
            }
            self.fields.reserve(HELD_FIELDS);
            let bottom = ffi::lua_gettop(state) - 2;
            let mut top = bottom;
            while cursor >= 0 {
                let (key, value) = (top + 1, top + 2);
                if ffi::lua_type(state, key) != ffi::LUA_TSTRING || !self.proceed() {
                    return false;
                }
                let place = if self.fields.len() - first < HELD_FIELDS {
                    top = value;
                    Place::Held(value)
                } else {
                    Place::Cursor(cursor - 1)
                };
                let field = Field::new(state, key, place);
                // Quotes, a colon and one byte of value. The bound stops a
                // cycle of large objects before `fields` outgrows the text.
                self.pending = self.pending.saturating_add(field.length + 4);
                if self.pending > MAX_BYTES {
                    return false;
                }
                self.fields.push(field);
                if let Place::Cursor(_) = place {
                    ffi::lua_settop(state, top);
                }
                cursor = ffi::lua_rawiter(state, table, cursor);
            }
            self.fields[first..].sort_unstable_by(|one, other| one.order(other));
            self.out.push(b'{');
            for index in first..self.fields.len() {
                if index > first {
                    self.out.push(b',');
                }
                let field = self.fields[index];
                if !self.text(field.bytes()) {
                    return false;
                }
                self.out.push(b':');
                // `value` leaves the stack as it found it.
                let written = match field.place {
                    Place::Held(value) => self.value(state, value, depth + 1),
                    Place::Cursor(cursor) => {
                        ffi::lua_rawiter(state, table, cursor);
                        let written = self.value(state, top + 2, depth + 1);
                        ffi::lua_settop(state, top);
                        written
                    }
                };
                if !written {
                    return false;
                }
            }
            ffi::lua_settop(state, bottom);
        }
        self.fields.truncate(first);
        self.pending = pending;
        self.out.push(b'}');
        self.out.len() <= MAX_BYTES
    }

    /// An array whose elements sit in the hash part, in no particular order.
    unsafe fn unordered_array(
        &mut self,
        state: *mut ffi::lua_State,
        table: c_int,
        depth: usize,
    ) -> bool {
        let mut count: c_int = 0;
        let mut highest = 0.0;
        // SAFETY: see `encode`.
        unsafe {
            let top = ffi::lua_gettop(state);
            let key = top + 1;
            let mut cursor = ffi::lua_rawiter(state, table, 0);
            while cursor >= 0 {
                if ffi::lua_type(state, key) != ffi::LUA_TNUMBER {
                    return false;
                }
                let index = ffi::lua_tonumber(state, key);
                if !(index >= 1.0 && index.fract() == 0.0) || count == c_int::MAX {
                    return false;
                }
                count += 1;
                highest = f64::max(highest, index);
                ffi::lua_settop(state, top);
                cursor = ffi::lua_rawiter(state, table, cursor);
            }
            // Dense means the indices are exactly 1 through `count`.
            if highest != f64::from(count) {
                return false;
            }
            self.out.push(b'[');
            for index in 1..=count {
                if index > 1 {
                    self.out.push(b',');
                }
                ffi::lua_rawgeti_(state, table, index);
                if !self.value(state, key, depth + 1) {
                    return false;
                }
                ffi::lua_settop(state, top);
            }
        }
        self.out.push(b']');
        self.out.len() <= MAX_BYTES
    }

    unsafe fn marked(&mut self, state: *mut ffi::lua_State, table: c_int) -> bool {
        // SAFETY: see `encode`. The lookup leaves the stack as it found it.
        unsafe { self.marks.contains(state, LOG, table) }
    }
}
