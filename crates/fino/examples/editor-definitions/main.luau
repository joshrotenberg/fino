--!strict
-- fino: script
local host = require("@fino/host")
local path = require("@fino/path")
local json = require("@fino/json")

local ctx = host.arguments(...)
local result = path.join(ctx, "jobs", "queued")
print(json.encode(result))
