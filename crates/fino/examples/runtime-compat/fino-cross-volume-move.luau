--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")

local ctx, args = host.arguments(...)
fs.move_file(ctx, assert(args[1], "expected source"), assert(args[2], "expected destination"), {
    overwrite = args[3] == "overwrite",
})
