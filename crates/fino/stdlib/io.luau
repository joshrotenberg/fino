--!strict
local types = require("@fino/io-types")
local check = require("@fino/context-check").check

local CHUNK = 16384
local DEFAULT_LIMIT = 16 * 1024 * 1024

return {
    read = function(ctx: types.ByteInputContext, maxBytes: number): string?
        check(ctx, "io", "io.read")
        local read = assert(ctx.io.read, "host does not provide byte input")
        return read(maxBytes)
    end,
    read_all = function(ctx: types.ByteInputContext, max_bytes: number?): string
        check(ctx, "io", "io.read_all")
        local limit = if max_bytes == nil then DEFAULT_LIMIT else max_bytes
        if type(limit) ~= "number" or not (limit >= 0 and limit % 1 == 0) then
            error("io.read_all: max_bytes must be a whole number, zero or greater", 2)
        end
        -- The CLI also takes the limit. It then returns all the input at once, and
        -- `true`, so that it can keep the input when a time limit ends the call.
        local read: (number, number) -> (string?, boolean?) =
            assert(ctx.io.read, "host does not provide byte input") :: any
        local parts: {string} = {}
        local size = 0
        while true do
            -- One byte over the limit is enough to tell that there is more.
            local part, ended = read(math.min(CHUNK, limit - size + 1), limit - size)
            if part == nil then
                return table.concat(parts)
            end
            size += #part
            if size > limit then
                error(`io.read_all: the input is larger than {limit} bytes`, 2)
            end
            table.insert(parts, part)
            if ended == true then
                return table.concat(parts)
            end
        end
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
