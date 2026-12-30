--!strict
-- fino: script
-- Run a command, show its output and also save it to a file, and fail when the command fails.
-- The log is written when the command ends or on Ctrl-C, not while it runs.
-- Usage: fino tee-log.luau LOG_FILE COMMAND [ARG ...]
-- Replaces: `set -o pipefail; make 2>&1 | tee build.log` (Bash)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

assert(#argv >= 2, "usage: tee-log.luau LOG_FILE COMMAND [ARG ...]")
local logFile = argv[1]
local command = table.move(argv, 2, #argv, 1, {})

-- Find out now that the log cannot be written, and not after a long run.
fs.write(ctx, logFile, "")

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
    error(`{command[1]} failed with status {status}, see {logFile}`, 0)
end
