--!strict
-- fino: script
local host = require("@fino/host")
local ctx = host.arguments(...)
assert(#ctx.fs.read("sample.txt") > 0, "sample must contain data")
