--!strict
-- fino: script
-- List the files not changed for a number of days, oldest first, and delete them on request.
-- `.git` and bare repositories are skipped.
-- Exits with 1 when DIRECTORY cannot be listed, and 2 for wrong usage.
-- Usage: fino old-files.luau [--delete] DIRECTORY DAYS
-- Replaces: `find DIRECTORY -type f -mtime +29 -delete` for 30 days, because find rounds down to whole days (shell)
local cli = require("@fino/cli")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "old-files",
    arguments = {
        directory = cli.string({help = "Where to look"}),
        days = cli.number({help = "Age in days, from 0"}),
    },
    options = {delete = cli.flag({help = "Delete the files, not only list them"})},
})
local delete, root, days = args.delete, args.directory, args.days
if days < 0 then
    process.exit(ctx, 2, `DAYS must be a number from 0, not {days}`)
end

-- True where Git keeps its data: in this directory, or in one of the LEVELS directories above it.
local function isGit(directory: string, levels: number): boolean
    local ok, head = pcall(fs.metadata, ctx, path.join(ctx, directory, "HEAD"))
    return path.basename(ctx, directory) == ".git" or ok and head ~= nil and fs.metadata(ctx, path.join(ctx, directory, "objects")) ~= nil
        or levels > 0 and isGit(path.join(ctx, directory, ".."), levels - 1)
end

type File = {modified: number, line: string, path: string}
local limit = os.time() - days * 86400
local old: {File} = if isGit(root, 40) then process.exit(ctx, 2, `{root} belongs to Git`) else {}
local function find(directory: string)
    local listed, entries = pcall(fs.list, ctx, directory)
    if not listed then process.exit(ctx, 1, `cannot list {directory}`) end
    for _, entry in entries do
        local child = path.join(ctx, directory, entry.name)
        local modified = (fs.metadata(ctx, child) or {modified = nil}).modified
        if entry.kind == "directory" and isGit(child, 0) then
            io.write_error_line(ctx, `skipped {child}: it belongs to Git`)
        elseif entry.kind == "directory" then
            find(child)
        -- A file without a recorded time is kept, because its age is unknown.
        elseif entry.kind == "file" and entry.name ~= ".git" and modified ~= nil and modified < limit then
            -- os.date gives nothing for a time before 1970.
            local date = if modified < 0 then "before 1970" else os.date("%Y-%m-%d", modified)
            table.insert(old, {modified = modified, line = `{date}  {child}`, path = child})
        end
    end
end
find(root)
table.sort(old, function(a: File, b: File): boolean
    return if a.modified ~= b.modified then a.modified < b.modified else a.path < b.path
end)

for _, file in old do
    if delete then
        fs.remove_file(ctx, file.path)
    end
    io.write_line(ctx, file.line)
end
io.write_line(ctx, if delete then `deleted {#old} files` else `{#old} files to delete (add --delete)`)
