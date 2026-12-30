--!strict
local types = require("@fino/io-types")
local check = require("@fino/context-check").check

return {
    read = function(ctx: types.ByteInputContext, maxBytes: number): string?
        check(ctx, "io", "io.read")
        local read = assert(ctx.io.read, "host does not provide byte input")
        return read(maxBytes)
    end,
    read_line = function(ctx: types.InputContext): string?
        check(ctx, "io", "io.read_line")
        return ctx.io.read_line()
    end,
    write = function(ctx: types.WriteContext, text: string)
        check(ctx, "io", "io.write")
        ctx.io.write(text)
    end,
    write_line = function(ctx: types.OutputContext, text: string)
        check(ctx, "io", "io.write_line")
        ctx.io.write_line(text)
    end,
    write_error = function(ctx: types.ErrorWriteContext, text: string)
        check(ctx, "io", "io.write_error")
        ctx.io.write_error(text)
    end,
    write_error_line = function(ctx: types.ErrorContext, text: string)
        check(ctx, "io", "io.write_error_line")
        ctx.io.write_error_line(text)
    end,
}
