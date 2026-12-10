--!strict
local types = require("@fino/io-types")

return {
    ["read-line"] = function(ctx: types.InputContext): string?
        return ctx.io["read-line"]()
    end,
    write = function(ctx: types.WriteContext, text: string)
        ctx.io.write(text)
    end,
    ["write-line"] = function(ctx: types.OutputContext, text: string)
        ctx.io["write-line"](text)
    end,
    ["write-error"] = function(ctx: types.ErrorWriteContext, text: string)
        ctx.io["write-error"](text)
    end,
    ["write-error-line"] = function(ctx: types.ErrorContext, text: string)
        ctx.io["write-error-line"](text)
    end,
}
