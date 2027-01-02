--!strict
-- fino: script
-- Print the largest files below a directory, with their size in bytes.
-- Exits with 1 when DIRECTORY cannot be listed, and 2 for wrong usage.
-- Usage: fino largest-files.luau [DIRECTORY] [COUNT]
-- Replaces: `find . -type f -printf '%s  %p\n' | sort -rn | head -n 10` (shell, with GNU find)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv > 2 then process.exit(ctx, 2, "usage: largest-files.luau [DIRECTORY] [COUNT]") end
local root = argv[1] or "."
local count = tonumber(argv[2] or "10") or 0
if count < 1 or count % 1 ~= 0 then
    process.exit(ctx, 2, `COUNT must be a whole number from 1, not "{argv[2]}"`)
end

type File = {path: string, size: number}

local files: {File} = {}
local there, info = pcall(fs.metadata, ctx, root .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 1, `cannot list {root}`) end
for entry in fs.walk(ctx, root) do
    local metadata = if entry.kind == "file" then fs.metadata(ctx, entry.path) else nil
    if metadata ~= nil then
        table.insert(files, {path = entry.path, size = metadata.size or 0})
    end
end
table.sort(files, function(a: File, b: File)
    if a.size ~= b.size then
        return a.size > b.size
    end
    return a.path < b.path
end)

for index = 1, math.min(count, #files) do
    io.write_line(ctx, string.format("%12d  %s", files[index].size, files[index].path))
end
