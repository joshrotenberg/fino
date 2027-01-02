--!strict
-- fino: script
-- Print a directory as an indented tree, down to a depth limit.
-- Links are shown with their target and not entered. They count as files.
-- Exits with 1 when DIRECTORY cannot be listed, and 2 for wrong usage.
-- Usage: fino tree.luau [DIRECTORY] [DEPTH]
-- Replaces: `tree -a -L 2 src`, or `find src -maxdepth 2` where `tree` is not installed (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv > 2 then process.exit(ctx, 2, "usage: tree.luau [DIRECTORY] [DEPTH]") end
local root = argv[1] or "."
local depth: number? = nil
if argv[2] ~= nil then
    local limit = tonumber(argv[2]) or 0
    if limit < 1 or limit % 1 ~= 0 then
        process.exit(ctx, 2, `DEPTH must be a whole number from 1, not "{argv[2]}"`)
    end
    depth = limit
end

local directories, files = 0, 0
local there, info = pcall(fs.metadata, ctx, root .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 1, `cannot list {root}`) end
io.write_line(ctx, root)
for entry in fs.walk(ctx, root, depth) do
    local label = entry.name
    if entry.kind == "directory" then
        directories += 1
        label ..= "/"
    else
        files += 1
        if entry.kind == "symlink" then
            label ..= " -> " .. fs.read_link(ctx, entry.path)
        end
    end
    io.write_line(ctx, string.rep("  ", entry.depth) .. label)
end
io.write_line(ctx, `{directories} directories, {files} files`)
