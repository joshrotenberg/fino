// Gives a loaded chunk the line numbers of the file it was generated from.
//
// Luau keeps a line for each instruction of a function and has no public call
// to set it. Error positions, tracebacks, debug.info and breakpoints all read
// that table. The vendored headers are those of the exact VM that Cargo.toml
// pins, and build.rs checks the version.
#include "lobject.h"
#include "lstate.h"

// From lmem.h, which is not among the vendored headers.
extern void* luaM_new_(lua_State* L, size_t nsize, uint8_t memcat);
extern void luaM_free_(lua_State* L, void* block, size_t osize, uint8_t memcat);

static int mapped(const int* lines, int count, int line)
{
    if (line <= 0)
        return line;
    return lines[(line > count ? count : line) - 1];
}

static void remap(lua_State* L, Proto* p, const int* lines, int count)
{
    if (p->lineinfo && p->sizecode > 0)
    {
        // Luau stores a base line for each run of instructions, and the
        // distance from it in a byte. A base for every instruction lets lines
        // come in any order. lvmload.cpp lays the two arrays out like this.
        const int absoffset = (p->sizecode + 3) & ~3;
        const int size = absoffset + p->sizecode * int(sizeof(int));
        uint8_t* info = static_cast<uint8_t*>(luaM_new_(L, size, p->memcat));
        int* absolute = reinterpret_cast<int*>(info + absoffset);
        for (int pc = 0; pc < p->sizecode; ++pc)
        {
            info[pc] = 0;
            absolute[pc] = mapped(lines, count, p->abslineinfo[pc >> p->linegaplog2] + p->lineinfo[pc]);
        }
        luaM_free_(L, p->lineinfo, p->sizelineinfo, p->memcat);
        p->lineinfo = info;
        p->abslineinfo = absolute;
        p->sizelineinfo = size;
        p->linegaplog2 = 0;
    }
    p->linedefined = mapped(lines, count, p->linedefined);
    for (int i = 0; i < p->sizep; ++i)
        remap(L, p->p[i], lines, count);
}

// The chunk is on top of the stack. lines[i] is the line that the generated
// line i + 1 comes from, and count is at least 1.
extern "C" void fino_remap_lines(lua_State* L, const int* lines, int count)
{
    const TValue* top = L->top - 1;
    if (ttisfunction(top) && !clvalue(top)->isC)
        remap(L, clvalue(top)->l.p, lines, count);
}
