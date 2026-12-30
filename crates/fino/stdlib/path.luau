--!strict
local types = require("@fino/path-types")
local check = require("@fino/context-check").check

local function join(ctx: types.Context, base: string, child: string): string
    check(ctx, "path", "path.join")
    return ctx.path.join(base, child)
end

local function normalize(ctx: types.NormalizeContext, value: string): string
    check(ctx, "path", "path.normalize")
    return ctx.path.normalize(value)
end

local function basename(ctx: types.BasenameContext, value: string): string?
    check(ctx, "path", "path.basename")
    return ctx.path.basename(value)
end

local function dirname(ctx: types.DirnameContext, value: string): string
    check(ctx, "path", "path.dirname")
    return ctx.path.dirname(value)
end

return {join = join, normalize = normalize, basename = basename, dirname = dirname}
