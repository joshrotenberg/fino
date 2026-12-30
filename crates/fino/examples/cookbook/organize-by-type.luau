--!strict
-- fino: script
-- Move the files of a directory into folders named after their extension.
-- Hidden files, files without an extension and subdirectories stay where they are.
-- Nothing is moved without --write, and no file is ever overwritten.
-- Usage: fino organize-by-type.luau [--write] DIRECTORY
-- Replaces: `for f in *.*; do mkdir -p "${f##*.}" && mv -n "$f" "${f##*.}/"; done` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local ctx, argv = host.arguments(...)

local write = argv[1] == "--write"
if write then
    table.remove(argv, 1)
end
if #argv ~= 1 then
    error("usage: organize-by-type.luau [--write] DIRECTORY", 0)
end
local directory = argv[1]

-- Check the whole plan before the first move, so a clash leaves every file in place.
local plan: {{name: string, folder: string}} = {}
for _, entry in fs.list(ctx, directory) do
    local extension = string.match(entry.name, "^[^.].*%.([^.]+)$")
    if entry.kind == "file" and extension ~= nil then
        local folder = string.lower(extension)
        local existing = fs.metadata(ctx, path.join(ctx, directory, folder))
        if existing ~= nil and existing.kind ~= "directory" then
            error(`{entry.name} needs a folder "{folder}", but a {existing.kind} has that name`, 0)
        elseif fs.metadata(ctx, path.join(ctx, path.join(ctx, directory, folder), entry.name)) ~= nil then
            error(`{entry.name} is already in {folder}`, 0)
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
