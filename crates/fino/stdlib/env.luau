--!strict
local types = require("@fino/env-types")

local function get(ctx: types.Context, name: string): string?
    return ctx.env.get(name)
end

return {get = get}
