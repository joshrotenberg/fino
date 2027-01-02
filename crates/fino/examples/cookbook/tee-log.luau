--!strict
-- fino: script
-- Run a command, show its output and also save it to a file, and fail when the command fails.
-- The log is written when the command ends or on Ctrl-C, not while it runs.
-- It cannot pass standard input on and stops when that is not empty. Fino cannot tell a terminal from a pipe,
-- so on a terminal add `< /dev/null`.
-- Exits with the status of the command, and 2 for wrong usage or a LOG_FILE that cannot be written.
-- Usage: fino tee-log.luau LOG_FILE COMMAND [ARG ...] < /dev/null
-- Replaces: `set -o pipefail; make 2>&1 | tee build.log` (Bash)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

if #argv < 2 then process.exit(ctx, 2, "usage: tee-log.luau LOG_FILE COMMAND [ARG ...]") end
local logFile = argv[1]
local command = table.move(argv, 2, #argv, 1, {})

-- A program cannot share the script's input. Input that is still open can bring data later, so refuse it too.
local ended, first = pcall(task.with_timeout, ctx, 0.2, function() return io.read(ctx, 1) end)
if not ended or first ~= nil then
    process.exit(ctx, 2, `standard input is not empty, and {command[1]} would not get it: add < /dev/null to run without it`)
end

-- Find out now that the log cannot be written, and not after a long run.
if not pcall(fs.write, ctx, logFile, "") then process.exit(ctx, 2, `cannot write {logFile}`) end

local output: {string} = {}
local status = 0
local ok, problem = pcall(function()
    task.scope(ctx, function(scope)
        -- One pipe for both streams keeps their lines in order.
        local child = process.spawn_shell(ctx, scope, 'exec "$@" 2>&1', command)
        child.close_stdin()
        for chunk in child.read_stdout do
            table.insert(output, chunk)
            io.write(ctx, chunk)
        end
        status = child.wait().status
    end)
end)
fs.write(ctx, logFile, table.concat(output))
if not ok then
    error(problem, 0)
elseif status ~= 0 then
    process.exit(ctx, status, `{command[1]} failed with status {status}, see {logFile}`)
end
