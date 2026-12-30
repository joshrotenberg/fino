--!strict
-- fino: script
-- Run a shell-style pipeline with a deadline: count unique words in a file.
-- Words are compared as bytes.
-- Usage: fino pipeline.luau FILE
-- Replaces: `tr -s '[:space:]' '\n' < FILE | sort -u | wc -l` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)

local file = argv[1] or process.exit(ctx, 2, "usage: pipeline.luau FILE")
-- Reading the file is not covered by the deadline, so accept only a regular file.
local metadata = fs.metadata(ctx, file)
if metadata == nil or metadata.kind ~= "file" then
    process.exit(ctx, 2, file .. " is not a regular file")
end

local output = task.with_timeout(ctx, 5, function()
    local collected = ""
    task.scope(ctx, function(scope)
        local pipeline = process.pipeline(ctx, scope, {
            {"tr", "-s", "[:space:]", "\n"},
            {"sed", "/^$/d"},
            {"sort", "-u"},
            {"wc", "-l"},
        }, {env = {LC_ALL = "C"}})
        pipeline.write(fs.read(ctx, file))
        pipeline.close_stdin()
        local chunk = pipeline.read_stdout()
        while chunk ~= nil do
            collected ..= chunk
            chunk = pipeline.read_stdout()
        end
        for stage, exit in pipeline.wait() do
            assert(exit.success, "pipeline stage " .. stage .. " failed")
        end
    end)
    return collected
end)
io.write_line(ctx, (string.gsub(output, "%s", "")) .. " unique words")
