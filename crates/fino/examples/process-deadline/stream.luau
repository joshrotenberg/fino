--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local env = require("@fino/env")
local ctx = host.arguments(...)
local timeout = assert(tonumber(env.get(ctx, "FINO_DEMO_TIMEOUT_MS") or "3000"))

local result = process.run(ctx, {"/bin/sh", "child.sh", "luau"}, {
    stdout = "inherit",
    stderr = "inherit",
    ["timeout-ms"] = timeout,
})
assert(result.success, "child exited " .. tostring(result.status))
