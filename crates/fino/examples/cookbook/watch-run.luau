--!strict
-- fino: script
-- Run a command now and again each time a file changes, until Ctrl-C or until the file is removed.
-- Exits with 1 when the command cannot be run, and 2 for wrong usage or a FILE that does not exist.
-- Usage: fino watch-run.luau FILE COMMAND [ARG ...]
-- Replaces: `echo notes.md | entr make html` (entr)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

if #argv < 2 then process.exit(ctx, 2, "usage: watch-run.luau FILE COMMAND [ARG ...]") end
local file = argv[1]
local command = table.move(argv, 2, #argv, 1, {})

local function stamp(): string?
    local metadata = fs.metadata(ctx, file)
    return if metadata then `{metadata.modified} {metadata.size}` else nil
end

local seen = stamp() or process.exit(ctx, 2, `{file} does not exist`)
task.scope(ctx, function(scope)
    local watch = fs.watch(ctx, scope, path.dirname(ctx, file))
    while true do
        local ran, result = pcall(function() return process.run(ctx, command, {stdout = "inherit", stderr = "inherit"}) end)
        if not ran then
            process.exit(ctx, 1, `cannot run {command[1]}`)
        end
        if not result.success then
            io.write_error_line(ctx, `{command[1]} failed with status {result.status}`)
        end
        -- The watch covers the whole directory, so wait until this file is a different one.
        local current: string? = seen
        while current == seen do
            watch.next()
            -- An editor can save in several steps. Let it finish.
            scope.wait(0.1)
            current = stamp()
        end
        if current == nil then
            io.write_line(ctx, `{file} was removed`)
            return
        end
        seen = current
    end
end)
