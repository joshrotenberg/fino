--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local json = require("@fino/json")
local path = require("@fino/path")
local workload = require("./path-workload")

local ctx = host.arguments(...)
local rows = workload(
    function(input) return path.normalize(ctx, input) end,
    function(input) return path.basename(ctx, input) end,
    function(input) return path.dirname(ctx, input) end,
    function(base, child)
        local joined = path.join(ctx, base, child)
        return joined, path.normalize(ctx, joined)
    end
)
io["write-line"](ctx, json.encode(rows))
