--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx, args = host.arguments(...)
local destination = assert(args[1], "expected a path for a new file")
assert(fs.metadata(ctx, destination) == nil, "example needs a path that does not exist")

fs.write(ctx, destination, "initial" .. string.char(0, 255) .. "\r\n")
local initial = assert(fs.metadata(ctx, destination))
assert(initial.kind == "file" and initial.size == 11)

local replacement = string.char(0, 255, 10)
fs.write(ctx, destination, replacement)
assert(ctx.fs.read(destination) == replacement)
local final = assert(fs.metadata(ctx, destination))
assert(final.kind == "file" and final.size == #replacement)
print(final.kind .. " " .. tostring(final.size) .. " bytes")
return final
