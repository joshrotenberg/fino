--!strict
-- fino: script
-- Run a command once for each line of standard input, N at a time, and report the failures.
-- The line becomes the last argument. Output is shown when a run ends, so runs never mix.
-- Exits with 1 when a run fails, and 2 for wrong usage.
-- Usage: fino run-parallel.luau N COMMAND [ARG ...] < LINES
-- Replaces: `xargs -P 4 -I{} gzip -k {} < files.txt` (shell)
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local usage = "usage: run-parallel.luau N COMMAND [ARG ...] < LINES"
local limit = tonumber(argv[1]) or process.exit(ctx, 2, usage)
if limit < 1 or limit % 1 ~= 0 then process.exit(ctx, 2, "N must be a positive whole number") end
if #argv < 2 then process.exit(ctx, 2, usage) end

local items: {string} = {}
for line in function() return io.read_line(ctx) end do
    if line ~= "" then
        table.insert(items, line)
    end
end

local started, failed = 0, 0
task.scope(ctx, function(scope)
    local function worker()
        while started < #items do
            started += 1
            local item = items[started]
            local command = table.move(argv, 2, #argv, 1, {})
            table.insert(command, item)
            -- The shell joins both streams, which keeps errors next to the output they belong to.
            local child = process.spawn_shell(ctx, scope, 'exec "$@" 2>&1', command)
            child.close_stdin()
            local output: {string} = {}
            for chunk in child.read_stdout do
                table.insert(output, chunk)
            end
            local exit = child.wait()
            io.write(ctx, table.concat(output))
            if not exit.success then
                failed += 1
                io.write_error_line(ctx, `failed with status {exit.status}: {item}`)
            end
        end
    end
    for _ = 1, math.min(limit, #items) do
        scope.spawn(worker)
    end
end)
if failed > 0 then
    process.exit(ctx, 1, `{failed} of {#items} runs failed`)
end
