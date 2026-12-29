--!strict
local types = require("@fino/io-types")

return {
    read = function(ctx: types.ByteInputContext, maxBytes: number): string?
        local read = assert(ctx.io.read, "host does not provide byte input")
        return read(maxBytes)
    end,
    read_line = function(ctx: types.InputContext): string?
        return ctx.io.read_line()
    end,
    write = function(ctx: types.WriteContext, text: string)
        ctx.io.write(text)
    end,
    write_line = function(ctx: types.OutputContext, text: string)
        ctx.io.write_line(text)
    end,
    write_error = function(ctx: types.ErrorWriteContext, text: string)
        ctx.io.write_error(text)
    end,
    write_error_line = function(ctx: types.ErrorContext, text: string)
        ctx.io.write_error_line(text)
    end,
}
