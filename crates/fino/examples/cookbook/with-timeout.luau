--!strict
-- fino: script
-- Run a command and stop it, with the processes it started, when it takes more than SECONDS.
-- When the command ends in time, a process that it left in the background goes on.
-- The command gets empty standard input.
-- Exits with 124 at the limit, 2 for wrong usage or a command that cannot be run, and otherwise with
-- the status of the command.
-- Usage: fino with-timeout.luau SECONDS COMMAND [ARG ...]
-- Replaces: `timeout -s KILL 30 make test` (shell with GNU coreutils)
local host = require("@fino/host")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local usage = "usage: with-timeout.luau SECONDS COMMAND [ARG ...]"
local seconds = tonumber(argv[1]) or process.exit(ctx, 2, usage)
if not (seconds > 0 and seconds < math.huge) then process.exit(ctx, 2, "SECONDS must be more than 0") end
local command = table.move(argv, 2, #argv, 1, {})
if #command == 0 then process.exit(ctx, 2, usage) end

local ok, result = pcall(function()
    return process.run(ctx, command, {
        stdout = "inherit",
        stderr = "inherit",
        timeout = seconds,
    })
end)
if not ok then
    -- The kind of failure is only in the text of the error.
    if string.find(tostring(result), "process.run: timeout:", 1, true) then
        process.exit(ctx, 124, `{command[1]} was stopped after {seconds} s`)
    end
    if string.find(tostring(result), "process.run: spawn:", 1, true) then
        process.exit(ctx, 2, `cannot run {command[1]}`)
    end
    error(result, 0)
elseif not result.success then
    process.exit(ctx, result.status, `{command[1]} failed with status {result.status}`)
end
