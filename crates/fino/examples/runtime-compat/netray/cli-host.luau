--!strict
local host = require("@fino/host")

return function(ctx: host.Context, argv: host.Args)
    local fs = {
        readFile = function(path: string)
            return ctx.fs.read_bounded(path, 4096)
        end,
        metadata = function(path: string)
            local info = ctx.fs.metadata(path)
            local kind = if info then info.kind else nil
            return {exists = info ~= nil, kind = if kind == "directory" then "dir" else kind}
        end,
        writeDir = function(path: string)
            ctx.fs.mkdir(path, {parents = true})
        end,
        writeFile = ctx.fs.write,
    }
    local process = {
        args = argv,
        exit = function(code: number): never
            error(`unexpected NetRay process.exit({code})`, 0)
        end,
    }
    return fs, process, {write = ctx.io.write, ewrite = ctx.io["write-error"]}
end
