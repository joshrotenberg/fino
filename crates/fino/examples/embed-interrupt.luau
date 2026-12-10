--!strict
local io = require("@fino/io")
local types = require("@fino/io-types")

return {
    update = function(ctx: types.OutputContext, state: {count: number}, wait: boolean)
        if wait then
            io["write-line"](ctx, "started")
            local remaining = 1000000
            while remaining > 0 do
                remaining -= 1
            end
            error("host cancellation did not reach Luau")
        end
        state.count += 1
        return state
    end,
}
