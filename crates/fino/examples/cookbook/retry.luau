--!strict
-- fino: script
-- Run a command until it succeeds, waiting twice as long after each failure.
-- Exits with the last status of the command, and 2 for wrong usage or a command that cannot be run.
-- Usage: fino retry.luau ATTEMPTS FIRST_DELAY_SECONDS COMMAND [ARG ...]
-- Replaces: `for i in 1 2 4 8; do make deploy && break; sleep $i; done` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local usage = "usage: retry.luau ATTEMPTS FIRST_DELAY_SECONDS COMMAND [ARG ...]"
local attempts = tonumber(argv[1]) or process.exit(ctx, 2, usage)
local delay = tonumber(argv[2]) or process.exit(ctx, 2, usage)
if attempts < 1 or attempts % 1 ~= 0 then process.exit(ctx, 2, "ATTEMPTS must be a whole number of 1 or more") end
if not (delay >= 0 and delay < math.huge) then process.exit(ctx, 2, "FIRST_DELAY_SECONDS must be a number of 0 or more") end
local command = table.move(argv, 3, #argv, 1, {})
if #command == 0 then process.exit(ctx, 2, usage) end

task.scope(ctx, function(scope)
    for attempt = 1, attempts do
        local ran, result = pcall(function() return process.run(ctx, command, {stdout = "inherit", stderr = "inherit"}) end)
        if not ran then
            process.exit(ctx, 2, `cannot run {command[1]}`)
        end
        if result.success then
            return
        elseif attempt == attempts then
            process.exit(ctx, result.status, `{command[1]} failed {attempts} times, last with status {result.status}`)
        end
        io.write_error_line(ctx, `attempt {attempt} failed with status {result.status}, next in {delay} s`)
        scope.wait(delay)
        delay *= 2
    end
end)
