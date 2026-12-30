--!strict
-- fino: script
-- Run a command and stop it, with the processes it started, when it takes more than SECONDS.
-- When the command ends in time, a process that it left in the background goes on.
-- The command gets empty standard input.
-- Usage: fino with-timeout.luau SECONDS COMMAND [ARG ...]
-- Replaces: `timeout -s KILL 30 make test` (shell with GNU coreutils)
local host = require("@fino/host")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local usage = "usage: with-timeout.luau SECONDS COMMAND [ARG ...]"
local seconds = tonumber(argv[1]) or error(usage)
assert(seconds > 0 and seconds < math.huge, "SECONDS must be more than 0")
local command = table.move(argv, 2, #argv, 1, {})
assert(#command > 0, usage)

local ok, result = pcall(function()
    return process.run(ctx, command, {
        stdout = "inherit",
        stderr = "inherit",
        timeout_ms = math.ceil(seconds * 1000),
    })
end)
if not ok then
    -- The kind of failure is only in the text of the error.
    if string.find(tostring(result), "process.run: timeout:", 1, true) then
        error(`{command[1]} was stopped after {seconds} s`, 0)
    end
    error(result, 0)
elseif not result.success then
    error(`{command[1]} failed with status {result.status}`, 0)
end
