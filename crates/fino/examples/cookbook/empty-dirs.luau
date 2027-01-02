--!strict
-- fino: script
-- List the directories that hold no files at any depth, and delete them on request.
-- `.git` and bare repositories are skipped, because Git needs some of its empty directories. The data
-- of other tools, such as `.hg` and `.svn`, is not known and not protected.
-- Exits with 1 when DIRECTORY cannot be listed, and 2 for wrong usage.
-- Usage: fino empty-dirs.luau [--delete] DIRECTORY
-- Replaces: `find DIRECTORY -mindepth 1 -type d -empty -delete`, which enters `.git` too (shell)
local cli = require("@fino/cli")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "empty-dirs",
    arguments = {directory = cli.string({help = "Where to look"})},
    options = {delete = cli.flag({help = "Delete the empty directories"})},
})
local delete, root = args.delete, args.directory

-- True where Git keeps its data: in this directory, or in one of the LEVELS directories above it.
local function isGit(directory: string, levels: number): boolean
    local ok, head = pcall(fs.metadata, ctx, path.join(ctx, directory, "HEAD"))
    return path.basename(ctx, directory) == ".git" or ok and head ~= nil and fs.metadata(ctx, path.join(ctx, directory, "objects")) ~= nil
        or levels > 0 and isGit(path.join(ctx, directory, ".."), levels - 1)
end
if isGit(root, 40) then
    process.exit(ctx, 2, `{root} belongs to Git`)
end
-- Inner directories come first, which is the order they have to be deleted in.
local empty: {string} = {}
local function isEmpty(directory: string): boolean
    local result = true
    local listed, entries = pcall(fs.list, ctx, directory)
    if not listed then process.exit(ctx, 1, `cannot list {directory}`) end
    for _, entry in entries do
        local child = path.join(ctx, directory, entry.name)
        local git = entry.kind == "directory" and isGit(child, 0)
        if git then
            io.write_error_line(ctx, `skipped {child}: it belongs to Git`)
        end
        if entry.kind == "directory" and not git and isEmpty(child) then
            table.insert(empty, child)
        else
            result = false
        end
    end
    return result
end
isEmpty(root)

for _, directory in empty do
    if delete then
        -- Not recursive, so a file that arrived after the check stops the script.
        fs.rmdir(ctx, directory)
    end
    io.write_line(ctx, directory)
end
io.write_line(ctx, if delete
    then `deleted {#empty} directories`
    else `{#empty} directories to delete (add --delete)`)
