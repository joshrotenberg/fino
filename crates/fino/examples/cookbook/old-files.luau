--!strict
-- fino: script
-- List the files not changed for a number of days, oldest first, and delete them on request.
-- Usage: fino old-files.luau [--delete] DIRECTORY DAYS
-- Replaces: `find DIRECTORY -type f -mtime +30 -delete` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)

local delete = argv[1] == "--delete"
if delete then
    table.remove(argv, 1)
end
if #argv ~= 2 then
    error("usage: old-files.luau [--delete] DIRECTORY DAYS", 0)
end
local days = tonumber(argv[2])
-- The comparison is written so that "nan" fails it too.
if days == nil or not (days >= 0) then
    error(`DAYS must be a number from 0, not "{argv[2]}"`, 0)
end

type File = {path: string, modified: number}

local limit = os.time() - days * 86400
local old: {File} = {}
for entry in fs.walk(ctx, argv[1]) do
    local metadata = if entry.kind == "file" then fs.metadata(ctx, entry.path) else nil
    -- A file without a recorded time is kept, because its age is unknown.
    if metadata ~= nil and metadata.modified ~= nil and metadata.modified < limit then
        table.insert(old, {path = entry.path, modified = metadata.modified})
    end
end
table.sort(old, function(a: File, b: File)
    if a.modified ~= b.modified then
        return a.modified < b.modified
    end
    return a.path < b.path
end)

for _, file in old do
    if delete then
        fs.remove_file(ctx, file.path)
    end
    io.write_line(ctx, os.date("%Y-%m-%d", file.modified) .. "  " .. file.path)
end
io.write_line(ctx, if delete then `deleted {#old} files` else `{#old} files to delete (add --delete)`)
