//! Which tables are JSON arrays, kept beside the tables rather than in them.
//!
//! A marked table sits in a weak-valued Luau list, the log, so a mark never
//! keeps its table alive. Marking appends the table to the log and notes its
//! address. The first question about a table files the noted addresses in a
//! map from address to slot. The address alone proves nothing, because a
//! collected table's address is reused. A table is marked only when the log
//! still holds that very table in the slot the map names.
//!
//! A Luau hash insert keyed by a table costs far more than the append, and a
//! document full of small arrays would pay it once per array.
//!
//! The log always has room for its next slot. Were Luau left to grow it, a
//! log that the collector had just emptied would count as sparse and move
//! into its hash part.
use std::{
    collections::HashMap,
    ffi::CStr,
    hash::{BuildHasherDefault, Hasher},
    os::raw::c_int,
};

use mlua::{Lua, Table, ffi};

const REGISTRY_KEY: &CStr = c"fino::json_arrays";
/// Slot of the log in its holder. The holder lets the log be replaced.
const LOG: c_int = 1;
/// The fewest slots a log has room for.
const MIN_CAPACITY: c_int = 64;
/// A log this short is never worth compacting before it is full.
const MIN_COMPACTION: c_int = 4096;

/// Table addresses are already distinct, so one multiplication spreads them.
/// The fold brings the well-mixed high bits down to the bucket index.
#[derive(Default)]
struct AddressHasher(u64);

impl Hasher for AddressHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_usize(usize::from(byte));
        }
    }

    fn write_usize(&mut self, address: usize) {
        let mixed = (self.0 ^ address as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = mixed ^ (mixed >> 32);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// The Rust half of the marks, stored as this VM's application data.
pub(super) struct Slots {
    /// The slot of every table in the first `len - noted.len()` slots.
    by_address: HashMap<usize, c_int, BuildHasherDefault<AddressHasher>>,
    /// The addresses of the tables in the slots after those, in slot order.
    noted: Vec<usize>,
    /// Slots in use. Collected tables leave empty slots behind.
    len: c_int,
    /// Slots the log has room for.
    capacity: c_int,
    /// The length at which the log is next compacted.
    compact_at: c_int,
}

impl Slots {
    /// Mark the table in `table` by appending it to the log in `log`.
    ///
    /// # Safety
    ///
    /// `log` must be an absolute stack index of `state` that holds this VM's
    /// log. `table` must be a valid index holding a table. Four stack slots
    /// must be free. A log out of room is replaced in the `log` slot, and
    /// Luau raises an error when it cannot allocate the new one.
    pub(super) unsafe fn append(&mut self, state: *mut ffi::lua_State, log: c_int, table: c_int) {
        // SAFETY: the caller guarantees the indices and the free slots. The
        // new slot is within the log's array, so the set allocates nothing.
        let address = unsafe {
            let mut table = table;
            if self.len >= self.capacity {
                table = ffi::lua_absindex(state, table);
                self.compact(state, log);
            }
            ffi::lua_pushvalue(state, table);
            ffi::lua_rawseti_(state, log, self.len + 1);
            ffi::lua_topointer(state, table)
        };
        self.len += 1;
        self.noted.push(address as usize);
    }

    /// Whether the table in `table` is marked.
    ///
    /// # Safety
    ///
    /// As for [`Slots::append`]. The log is never replaced.
    pub(super) unsafe fn contains(
        &mut self,
        state: *mut ffi::lua_State,
        log: c_int,
        table: c_int,
    ) -> bool {
        if !self.noted.is_empty() {
            // A later table at an address replaces a collected earlier one.
            let first = self.len - self.noted.len() as c_int + 1;
            self.by_address.reserve(self.noted.len());
            self.by_address.extend(self.noted.drain(..).zip(first..));
        }
        // SAFETY: the caller guarantees the indices and the free slots. The
        // lookup pops the one value it pushes.
        unsafe {
            let address = ffi::lua_topointer(state, table);
            let Some(&slot) = self.by_address.get(&(address as usize)) else {
                return false;
            };
            ffi::lua_rawgeti_(state, log, slot);
            let found = ffi::lua_topointer(state, -1);
            ffi::lua_settop(state, -2);
            found == address
        }
    }

    /// Close the gaps collected tables left in the log. Then move the
    /// survivors to a larger log when they fill half of this one, or to a
    /// smaller log when they fill less than an eighth of it.
    ///
    /// # Safety
    ///
    /// As for [`Slots::append`].
    unsafe fn compact(&mut self, state: *mut ffi::lua_State, log: c_int) {
        // Every survivor may move, so all of them are noted afresh.
        self.by_address.clear();
        self.noted.clear();
        let old = self.len;
        let mut live = 0;
        // SAFETY: the caller guarantees the index and the free slots. Raw
        // gets and sets run no metamethods. Sets within the log's array
        // allocate nothing, so only creating the new log can fail, and by
        // then this state describes the old one.
        unsafe {
            for slot in 1..=old {
                if ffi::lua_rawgeti_(state, log, slot) == ffi::LUA_TTABLE {
                    live += 1;
                    self.noted.push(ffi::lua_topointer(state, -1) as usize);
                    if live != slot {
                        ffi::lua_rawseti_(state, log, live);
                        continue;
                    }
                }
                ffi::lua_settop(state, -2);
            }
            for slot in live + 1..=old {
                ffi::lua_pushnil(state);
                ffi::lua_rawseti_(state, log, slot);
            }
            self.len = live;
            self.compact_at = live.saturating_mul(2).max(MIN_COMPACTION);
            let capacity = if live >= self.capacity / 2 {
                self.capacity.saturating_mul(2).max(MIN_CAPACITY)
            } else if live < self.capacity / 8 && self.capacity > MIN_CAPACITY {
                (live * 2).max(MIN_CAPACITY)
            } else {
                return;
            };
            ffi::lua_createtable(state, capacity, 0);
            let replacement = ffi::lua_gettop(state);
            if ffi::lua_getmetatable(state, log) != 0 {
                ffi::lua_setmetatable(state, replacement);
            }
            for slot in 1..=live {
                ffi::lua_rawgeti_(state, log, slot);
                ffi::lua_rawseti_(state, replacement, slot);
            }
            ffi::lua_rawgetfield(state, ffi::LUA_REGISTRYINDEX, REGISTRY_KEY.as_ptr());
            ffi::lua_pushvalue(state, replacement);
            ffi::lua_rawseti_(state, -2, LOG);
            ffi::lua_settop(state, replacement);
            ffi::lua_replace(state, log);
            if capacity < self.capacity {
                self.by_address.shrink_to(capacity as usize);
                self.noted.shrink_to(capacity as usize);
            }
            self.capacity = capacity;
        }
    }
}

/// This VM's marks: the holder of the log. Creates them on first use.
pub(super) fn holder(lua: &Lua) -> mlua::Result<Table> {
    let key = REGISTRY_KEY.to_str().map_err(mlua::Error::external)?;
    if let Some(holder) = lua.named_registry_value(key)? {
        return Ok(holder);
    }
    let weak_values = lua.create_table()?;
    weak_values.raw_set("__mode", "v")?;
    let log = lua.create_table_with_capacity(MIN_CAPACITY as usize, 0)?;
    log.set_metatable(Some(weak_values))?;
    let holder = lua.create_table_with_capacity(1, 0)?;
    holder.raw_set(LOG, log)?;
    lua.set_app_data(Slots {
        by_address: HashMap::default(),
        noted: Vec::new(),
        len: 0,
        capacity: MIN_CAPACITY,
        compact_at: MIN_COMPACTION,
    });
    lua.set_named_registry_value(key, &holder)?;
    Ok(holder)
}

/// Replace the holder in stack slot 1 with its log.
///
/// # Safety
///
/// Slot 1 of `state` must hold the holder, and one stack slot must be free.
pub(super) unsafe fn open(state: *mut ffi::lua_State) {
    // SAFETY: the caller guarantees the holder and the free slot.
    unsafe {
        ffi::lua_rawgeti_(state, 1, LOG);
        ffi::lua_replace(state, 1);
    }
}

/// Run `body` with the slots of the holder's log. First compact a log that
/// has grown to twice what was live at the last compaction.
pub(super) fn with<R>(
    lua: &Lua,
    holder: &Table,
    body: impl FnOnce(&mut Slots) -> mlua::Result<R>,
) -> mlua::Result<R> {
    let mut slots = lua
        .app_data_mut::<Slots>()
        .ok_or_else(|| mlua::Error::runtime("JSON array marks are missing"))?;
    if slots.len >= slots.compact_at {
        // SAFETY: exec_raw locks this VM and runs the closure in a protected
        // call whose only stack slot is the holder. The closure owns nothing
        // that needs dropping.
        unsafe {
            lua.exec_raw::<()>(holder, |state| {
                open(state);
                slots.compact(state, 1);
                ffi::lua_settop(state, 0);
            })
        }?;
    }
    body(&mut slots)
}

pub(super) fn contains(lua: &Lua, holder: &Table, table: &Table) -> mlua::Result<bool> {
    with(lua, holder, |slots| {
        let mut marked = false;
        // SAFETY: as in `with`, with the table in the second stack slot.
        unsafe {
            lua.exec_raw::<()>((holder, table), |state| {
                open(state);
                marked = slots.contains(state, 1, 2);
                ffi::lua_settop(state, 0);
            })
        }?;
        Ok(marked)
    })
}

pub(super) fn insert(lua: &Lua, holder: &Table, table: &Table) -> mlua::Result<()> {
    with(lua, holder, |slots| {
        if slots.len < slots.capacity {
            let log: Table = holder.raw_get(LOG)?;
            log.raw_set(slots.len + 1, table)?;
            slots.len += 1;
            slots.noted.push(table.to_pointer() as usize);
            return Ok(());
        }
        // SAFETY: as in `with`, with the table in the second stack slot.
        unsafe {
            lua.exec_raw::<()>((holder, table), |state| {
                open(state);
                slots.append(state, 1, 2);
                ffi::lua_settop(state, 0);
            })
        }
    })
}
