--!strict
-- fino: script
-- Run a command, show its output and also save it to a file, and fail when the command fails.
-- The log is written when the command ends or on Ctrl-C, not while it runs.
-- The command gets empty standard input. The script stops when there is input for it.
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

-- A program cannot share the script's input. Refuse waiting input, so that none gets lost unseen.
local ended, first = pcall(task.with_timeout, ctx, 0.2, function() return io.read(ctx, 1) end)
if not ended then
    io.write_error_line(ctx, `{command[1]} gets empty standard input`)
elseif first ~= nil then
    error(`there is standard input, and tee-log does not pass it on to {command[1]}`, 0)
end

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
