--!strict
-- fino: script
-- Run a command until it succeeds, waiting twice as long after each failure.
-- Usage: fino retry.luau ATTEMPTS FIRST_DELAY_SECONDS COMMAND [ARG ...]
-- Replaces: `for i in 1 2 4 8; do make deploy && break; sleep $i; done` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local usage = "usage: retry.luau ATTEMPTS FIRST_DELAY_SECONDS COMMAND [ARG ...]"
local attempts = tonumber(argv[1]) or error(usage)
local delay = tonumber(argv[2]) or error(usage)
assert(attempts >= 1 and attempts % 1 == 0, "ATTEMPTS must be a whole number of 1 or more")
assert(delay >= 0 and delay < math.huge, "FIRST_DELAY_SECONDS must be a number of 0 or more")
local command = table.move(argv, 3, #argv, 1, {})
assert(#command > 0, usage)

task.scope(ctx, function(scope)
    for attempt = 1, attempts do
        local result = process.run(ctx, command, {stdout = "inherit", stderr = "inherit"})
        if result.success then
            return
        elseif attempt == attempts then
            error(`{command[1]} failed {attempts} times, last with status {result.status}`)
        end
        io.write_error_line(ctx, `attempt {attempt} failed with status {result.status}, next in {delay} s`)
        scope.wait(delay)
        delay *= 2
    end
end)
