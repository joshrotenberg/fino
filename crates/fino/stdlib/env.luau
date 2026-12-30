--!strict
local types = require("@fino/env-types")
local check = require("@fino/context-check").check

local function get(ctx: types.Context, name: string): string?
    check(ctx, "env", "env.get")
    return ctx.env.get(name)
end

return {get = get}
