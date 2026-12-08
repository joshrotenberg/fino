--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local ctx = host.arguments(...)

assert(#ctx.fs.read("fino.toml") > 0, "empty project manifest")
io["write-line"](ctx, "Luau read fino.toml")
