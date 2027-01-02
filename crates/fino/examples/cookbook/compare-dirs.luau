--!strict
-- fino: script
-- List the files that are only in one of two directories or differ, and fail if there are any.
-- Files are compared by content and links by their target. Empty directories are ignored.
-- Exits with 1 when there are differences, and 2 for wrong usage or a directory that cannot be listed.
-- Usage: fino compare-dirs.luau LEFT RIGHT
-- Replaces: `diff -rq LEFT RIGHT` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

if #argv ~= 2 then process.exit(ctx, 2, "usage: compare-dirs.luau LEFT RIGHT") end
local left, right = argv[1], argv[2]
-- The kind of everything below a directory that is not a directory, by relative path.
local function kindsBelow(root: string): {[string]: string}
    local skip = #path.join(ctx, root, "")
    local kinds: {[string]: string} = {}
    -- A traceback would end with 1, which here means that there are differences.
    local listed = pcall(function()
        for entry in fs.walk(ctx, root) do
            if entry.kind ~= "directory" then
                kinds[string.sub(entry.path, skip + 1)] = entry.kind
            end
        end
    end)
    if not listed then process.exit(ctx, 2, `cannot list {root}`) end
    return kinds
end

local function same(kind: string, a: string, b: string): boolean
    if kind == "symlink" then
        return fs.read_link(ctx, a) == fs.read_link(ctx, b)
    end
    -- Reading a pipe or a device could wait forever, so those count as equal.
    return kind ~= "file" or fs.read(ctx, a) == fs.read(ctx, b)
end

local leftKinds, rightKinds = kindsBelow(left), kindsBelow(right)
local differences: {[string]: string} = {}
for file, kind in leftKinds do
    if rightKinds[file] == nil then
        differences[file] = `only in {left}: {file}`
    elseif rightKinds[file] ~= kind or not same(kind, path.join(ctx, left, file), path.join(ctx, right, file)) then
        differences[file] = `differs: {file}`
    end
end
for file in rightKinds do
    if leftKinds[file] == nil then
        differences[file] = `only in {right}: {file}`
    end
end

local files: {string} = {}
for file in differences do
    table.insert(files, file)
end
table.sort(files)
for _, file in files do
    io.write_line(ctx, differences[file])
end
if #files > 0 then
    process.exit(ctx, 1, `{#files} differences`)
end
