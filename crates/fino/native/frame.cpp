// What the running C function's caller does with its results.
//
// Luau has no public call for this. The answer is in the call frame, which
// Luau's own native code generator reads as well. The vendored headers are
// those of the exact VM that Cargo.toml pins, and build.rs checks the version.
#include "lstate.h"

extern "C" bool fino_result_is_used(lua_State* L)
{
    return L->ci->nresults != 0;
}
