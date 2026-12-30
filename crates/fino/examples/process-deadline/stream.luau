--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local env = require("@fino/env")
local ctx = host.arguments(...)
local timeout = assert(tonumber(env.get(ctx, "FINO_DEMO_TIMEOUT") or "3"))

local result = process.run(ctx, {"/bin/sh", "child.sh", "luau"}, {
    stdout = "inherit",
    stderr = "inherit",
    timeout = timeout,
})
assert(result.success, "child exited " .. tostring(result.status))
