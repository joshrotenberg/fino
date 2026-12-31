// One bit of a table's header that says that the table is a list.
//
// Luau gives an object's `marked` byte to its garbage collector, which uses
// four of the eight bits and carries the others along. The vendored headers
// are those of the exact VM that Cargo.toml pins, and build.rs checks the
// version.
#include "lobject.h"
#include "lgc.h"

static const int kArray = 1 << 7;

static_assert((kArray & (WHITEBITS | bitmask(BLACKBIT) | bitmask(FIXEDBIT))) == 0, "Luau uses the bit itself");

// Replace the top `count` stack values with a marked table that lists them.
// The table needs a free stack slot, and Luau raises an error when it cannot
// allocate it.
extern "C" void fino_new_array(lua_State* L, int count)
{
    lua_createtable(L, count, 0);
    StkId created = L->top - 1;
    StkId first = created - count;
    LuaTable* t = hvalue(created);
    LUAU_ASSERT(t->sizearray == count && iswhite(obj2gco(t)));
    // The collector has not reached a table this new, so its values need no
    // barrier.
    for (int i = 0; i < count; i++)
        setobj2t(L, &t->array[i], first + i);
    t->marked |= kArray;
    setobj2s(L, first, created);
    L->top = first + 1;
}

extern "C" void fino_mark_array(const void* table)
{
    LuaTable* t = static_cast<LuaTable*>(const_cast<void*>(table));
    LUAU_ASSERT(t->tt == LUA_TTABLE);
    t->marked |= kArray;
}

extern "C" bool fino_is_marked_array(const void* table)
{
    const LuaTable* t = static_cast<const LuaTable*>(table);
    LUAU_ASSERT(t->tt == LUA_TTABLE);
    return (t->marked & kArray) != 0;
}
