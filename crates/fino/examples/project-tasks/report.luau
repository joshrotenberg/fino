--!strict
local host = require("@fino/host")
local fs = require("@fino/fs")
local io = require("@fino/io")

return {tasks = {
    ["count-lines"] = function(ctx: host.Context)
        io["write-line"](ctx, ("Luau counted %d lines"):format(#fs["read-lines"](ctx, "fino.toml")))
    end,
    finish = function(ctx: host.Context, argv: host.Args)
        io["write-line"](ctx, table.concat(argv, "|"))
    end,
}}
