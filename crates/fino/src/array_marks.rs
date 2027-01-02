//! Which tables are lists, kept in the tables themselves. JSON, TOML and YAML
//! share the mark.
//!
//! A list that is emptied after decoding still encodes as `[]`. The mark is
//! one bit of the table's header that Luau does not use, so it costs nothing
//! to set, to keep or to look up, and it goes with its table. A clone of the
//! table starts without it. See `native/table.cpp`.
use std::os::raw::{c_int, c_void};

use mlua::{Table, ffi};

unsafe extern "C-unwind" {
    fn fino_new_array(state: *mut ffi::lua_State, count: c_int);
}

unsafe extern "C" {
    fn fino_mark_array(table: *const c_void);
    fn fino_is_marked_array(table: *const c_void) -> bool;
}

/// Whether `native/table.cpp` knows the layout of a Luau value. It is built
/// for vectors of three components, and a host can choose four through mlua,
/// which makes every value larger. A table's header is the same for both.
const KNOWN_VALUES: bool = size_of::<mlua::Vector>() == 3 * size_of::<f32>();

/// Replace the top `count` stack values with a marked table that lists them.
///
/// # Safety
///
/// `state` must hold `count` values above the current call's base and have a
/// free slot. Luau raises an error when it cannot allocate the table.
pub(crate) unsafe fn collect(state: *mut ffi::lua_State, count: c_int) {
    // SAFETY: the caller guarantees the values and the slot. The new table
    // goes below its values, and each store pops the last of them.
    unsafe {
        if KNOWN_VALUES {
            return fino_new_array(state, count);
        }
        ffi::lua_createtable(state, count, 0);
        ffi::lua_insert(state, -(count + 1));
        for slot in (1..=count).rev() {
            ffi::lua_rawseti_(state, -(slot + 1), slot);
        }
        mark(state, -1);
    }
}

/// Mark the table in `table`.
///
/// # Safety
///
/// `table` must be a valid index of `state` that holds a table.
pub(crate) unsafe fn mark(state: *mut ffi::lua_State, table: c_int) {
    // SAFETY: the pointer of a table on the stack is that of a live object.
    unsafe { fino_mark_array(ffi::lua_topointer(state, table)) }
}

/// Whether the table in `table` is marked.
///
/// # Safety
///
/// As for [`mark`].
pub(crate) unsafe fn is_marked(state: *mut ffi::lua_State, table: c_int) -> bool {
    // SAFETY: as in `mark`.
    unsafe { fino_is_marked_array(ffi::lua_topointer(state, table)) }
}

pub(crate) fn contains(table: &Table) -> bool {
    // SAFETY: the handle keeps the table alive, and its pointer is that of
    // the object. Handles stay on the thread that runs the VM.
    unsafe { fino_is_marked_array(table.to_pointer()) }
}

pub(crate) fn insert(table: &Table) {
    // SAFETY: as in `contains`.
    unsafe { fino_mark_array(table.to_pointer()) }
}
