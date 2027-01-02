--!strict
-- fino: script
-- Find the `target`, `node_modules` and `dist` directories below a directory, and delete them on request.
-- Only the names count, so read the list before you add --delete. `.git` and bare repositories are
-- skipped, and so is a build directory that holds one or that cannot be read in full. The data of
-- other tools, such as `.hg` and `.svn`, is not known and not protected.
-- Exits with 1 when DIRECTORY cannot be listed, and 2 for wrong usage.
-- Usage: fino clean-build-dirs.luau [--delete] DIRECTORY
-- Replaces: `find . -type d \( -name target -o -name node_modules -o -name dist \) -prune -exec rm -rf {} +` (shell)
local cli = require("@fino/cli")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "clean-build-dirs",
    arguments = {directory = cli.string({help = "Where to look"})},
    options = {delete = cli.flag({help = "Delete what was found"})},
})
local delete, root = args.delete, args.directory
-- True where Git keeps its data: in this directory, or in one of the LEVELS directories above it.
local function isGit(directory: string, levels: number): boolean
    local ok, head = pcall(fs.metadata, ctx, path.join(ctx, directory, "HEAD"))
    return path.basename(ctx, directory) == ".git" or ok and head ~= nil and fs.metadata(ctx, path.join(ctx, directory, "objects")) ~= nil
        or levels > 0 and isGit(path.join(ctx, directory, ".."), levels - 1)
end
local names = {target = true, node_modules = true, dist = true}
local found: {string} = if isGit(root, 40) then process.exit(ctx, 2, `{root} belongs to Git`) else {}
local function find(directory: string)
    local listed, entries = pcall(fs.list, ctx, directory)
    if not listed then process.exit(ctx, 1, `cannot list {directory}`) end
    for _, entry in entries do
        local child = path.join(ctx, directory, entry.name)
        if entry.kind == "directory" and isGit(child, 0) then
            io.write_error_line(ctx, `skipped {child}: it belongs to Git`)
        elseif entry.kind == "directory" and names[entry.name] then
            table.insert(found, child)
        elseif entry.kind == "directory" then
            find(child)
        end
    end
end
find(root)
-- Look through every directory before the first one is deleted.
local plan: {string} = {}
for _, directory in found do
    local bytes = 0
    local ok, problem = pcall(function()
        for entry in fs.walk(ctx, directory) do
            local git = entry.name == ".git" or entry.kind == "directory" and isGit(entry.path, 0)
            local metadata = if git then error(`{entry.path} belongs to Git`, 0) else fs.metadata(ctx, entry.path)
            bytes += if metadata ~= nil and metadata.kind == "file" then metadata.size or 0 else 0
        end
    end)
    if ok then
        table.insert(plan, directory)
        io.write_line(ctx, string.format("%12d  %s", bytes, directory))
    else
        io.write_error_line(ctx, `skipped {directory}: {string.match(tostring(problem), "[^\n]+")}`)
    end
end
for _, directory in if delete then plan else {} do
    fs.rmdir(ctx, directory, {recursive = true})
end
io.write_line(ctx, if delete then `deleted {#plan} directories` else `{#plan} directories to delete (add --delete)`)
