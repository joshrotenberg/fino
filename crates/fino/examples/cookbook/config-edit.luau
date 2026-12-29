--!strict
-- fino: script
-- Read a TOML file, bump its integer `build` key and write it back.
-- Usage: fino config-edit.luau FILE
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local toml = require("@fino/toml")
local ctx, argv = host.arguments(...)

local file = assert(argv[1], "usage: config-edit.luau FILE")
local config = toml.decode(ctx.fs.read(file))
local build = config.build
assert(build == nil or type(build) == "number", "build must be an integer")
local nextBuild = (build or 0) + 1
config.build = nextBuild
fs.write(ctx, file, toml.encode(config))
io["write-line"](ctx, string.format("%s: build %d", file, nextBuild))
