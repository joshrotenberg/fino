--!strict
-- fino: script
-- Move the files of a directory into folders named after their extension.
-- Hidden files, files without an extension and subdirectories stay where they are. An extension
-- has letters, digits, `_`, `+` and `-` only, and the folder gets its name in lower case.
-- Nothing is moved without --write, and no file is ever overwritten.
-- Exits with 1 when DIRECTORY cannot be listed or a file is in the way, and 2 for wrong usage.
-- Usage: fino organize-by-type.luau [--write] DIRECTORY
-- Replaces: `for f in *.*; do [ -f "$f" ] && mkdir -p "${f##*.}" && mv -n "$f" "${f##*.}/"; done` (shell)
local cli = require("@fino/cli")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "organize-by-type",
    arguments = {directory = cli.string({help = "Where the files are"})},
    options = {write = cli.flag({help = "Move the files, not only show the plan"})},
})
local write, directory = args.write, args.directory
-- True where Git keeps its data: in this directory, or in one of the LEVELS directories above it.
local function isGit(directory: string, levels: number): boolean
    local ok, head = pcall(fs.metadata, ctx, path.join(ctx, directory, "HEAD"))
    return path.basename(ctx, directory) == ".git" or ok and head ~= nil and fs.metadata(ctx, path.join(ctx, directory, "objects")) ~= nil
        or levels > 0 and isGit(path.join(ctx, directory, ".."), levels - 1)
end
if isGit(directory, 40) then
    process.exit(ctx, 2, `{directory} belongs to Git`)
end

-- Check the whole plan before the first move, so a clash leaves every file in place.
local plan: {{name: string, folder: string}} = {}
local listed, entries = pcall(fs.list, ctx, directory)
if not listed then process.exit(ctx, 1, `cannot list {directory}`) end
for _, entry in entries do
    local extension = string.match(entry.name, "^[^.].*%.([%w_+-]+)$")
    if entry.kind == "file" and extension ~= nil then
        local folder = string.lower(extension)
        local existing = fs.metadata(ctx, path.join(ctx, directory, folder))
        if existing ~= nil and existing.kind ~= "directory" then
            process.exit(ctx, 1, `{entry.name} needs a folder "{folder}", but a {existing.kind} has that name`)
        elseif fs.metadata(ctx, path.join(ctx, path.join(ctx, directory, folder), entry.name)) ~= nil then
            process.exit(ctx, 1, `{entry.name} is already in {folder}`)
        end
        table.insert(plan, {name = entry.name, folder = folder})
    end
end

for _, step in plan do
    if write then
        local folder = path.join(ctx, directory, step.folder)
        fs.mkdir(ctx, folder, {parents = true})
        fs.move_file(ctx, path.join(ctx, directory, step.name), path.join(ctx, folder, step.name))
    end
    io.write_line(ctx, `{step.name} -> {step.folder}/`)
end
io.write_line(ctx, if write then `moved {#plan} files` else `{#plan} files to move (add --write)`)
