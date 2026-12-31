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
