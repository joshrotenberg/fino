--!strict
-- fino: script
-- Run a command for each line on stdin, and start at most N per second.
-- The line is the last argument of the command. Empty lines are skipped.
-- Exits with 1 when a command fails or cannot be run, and 2 for wrong usage.
-- Usage: fino rate-limit.luau N COMMAND [ARG ...] < items.txt
-- Replaces: `while read -r id; do ./sync "$id" < /dev/null; sleep 0.2; done < ids.txt` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local usage = "usage: rate-limit.luau N COMMAND [ARG ...] < items.txt"
local rate = tonumber(argv[1]) or process.exit(ctx, 2, usage)
if not (rate > 0 and 1 / rate < math.huge and #argv >= 2) then process.exit(ctx, 2, usage) end

local total, failed = 0, 0
task.scope(ctx, function(scope)
    local due = os.clock()
    for item in function() return io.read_line(ctx) end do
        if item ~= "" then
            -- Count from the last start, so the time a command takes is part of the interval.
            scope.wait(math.max(0, due - os.clock()))
            due = os.clock() + 1 / rate
            local command = table.move(argv, 2, #argv, 1, {})
            table.insert(command, item)
            total += 1
            local ran, result = pcall(function() return process.run(ctx, command, {stdout = "inherit", stderr = "inherit"}) end)
            if not ran then
                process.exit(ctx, 1, `cannot run {command[1]}`)
            end
            if not result.success then
                failed += 1
                io.write_error_line(ctx, `{item}: status {result.status}`)
            end
        end
    end
end)
if failed > 0 then
    process.exit(ctx, 1, `{failed} of {total} items failed`)
end
