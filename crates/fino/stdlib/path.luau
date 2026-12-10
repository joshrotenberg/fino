--!strict
local types = require("@fino/path-types")

local function join(ctx: types.Context, base: string, child: string): string
    return ctx.path.join(base, child)
end

return {join = join}
