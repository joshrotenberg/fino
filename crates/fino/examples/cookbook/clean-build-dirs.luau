--!strict
-- fino: script
-- Find the `target`, `node_modules` and `dist` directories below a directory, and delete them on request.
-- Only the names count, so read the list before you add --delete. `.git` is never entered.
-- Usage: fino clean-build-dirs.luau [--delete] DIRECTORY
-- Replaces: `find . -type d \( -name target -o -name node_modules -o -name dist \) -prune -exec rm -rf {} +` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local ctx, argv = host.arguments(...)

local delete = argv[1] == "--delete"
if delete then
    table.remove(argv, 1)
end
if #argv ~= 1 then
    error("usage: clean-build-dirs.luau [--delete] DIRECTORY", 0)
end

local names = {target = true, node_modules = true, dist = true}
local found: {string} = {}

-- fs.walk cannot leave out a directory, so this goes down with fs.list.
-- A branch called dist/fix makes a `dist` directory inside `.git`, which must stay.
local function find(directory: string)
    for _, entry in fs.list(ctx, directory) do
        local child = path.join(ctx, directory, entry.name)
        if entry.kind == "directory" and names[entry.name] then
            table.insert(found, child)
        elseif entry.kind == "directory" and entry.name ~= ".git" then
            find(child)
        end
    end
end
find(argv[1])

local total = 0
for _, directory in found do
    local bytes = 0
    for entry in fs.walk(ctx, directory) do
        local metadata = if entry.kind == "file" then fs.metadata(ctx, entry.path) else nil
        bytes += if metadata ~= nil then metadata.size or 0 else 0
    end
    if delete then
        fs.rmdir(ctx, directory, {recursive = true})
    end
    total += bytes
    io.write_line(ctx, string.format("%12d  %s", bytes, directory))
end
io.write_line(ctx, if delete
    then `deleted {#found} directories, {total} bytes`
    else `{#found} directories to delete, {total} bytes (add --delete)`)
