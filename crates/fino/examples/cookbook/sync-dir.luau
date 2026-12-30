--!strict
-- fino: script
-- Copy the new and changed files of a directory to another one, and list the extra files there.
-- Files are compared by content. Links and empty directories are left out.
-- Nothing is written without --write, and extra files are never deleted.
-- Usage: fino sync-dir.luau [--write] SOURCE DESTINATION
-- Replaces: `rsync -rcni --delete SOURCE/ DESTINATION/`, then again without `-n` and `--delete` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local ctx, argv = host.arguments(...)

local write = argv[1] == "--write"
if write then
    table.remove(argv, 1)
end
if #argv ~= 2 then
    error("usage: sync-dir.luau [--write] SOURCE DESTINATION", 0)
end
local source, destination = argv[1], argv[2]

-- Paths below a directory, relative to it.
local function filesBelow(root: string): {string}
    local skip = #path.join(ctx, root, "")
    local found: {string} = {}
    for entry in fs.walk(ctx, root) do
        if entry.kind == "file" then
            table.insert(found, string.sub(entry.path, skip + 1))
        end
    end
    return found
end

local plan: {{from: string, to: string, line: string}} = {}
local wanted: {[string]: boolean} = {}
for _, file in filesBelow(source) do
    wanted[file] = true
    local from, to = path.join(ctx, source, file), path.join(ctx, destination, file)
    local old = fs.metadata(ctx, to)
    if old ~= nil and old.kind ~= "file" then
        error(`{to} is a {old.kind}, not a file`, 0)
    elseif old == nil or fs.read(ctx, from) ~= fs.read(ctx, to) then
        table.insert(plan, {from = from, to = to, line = `{if old == nil then "new" else "changed"}: {file}`})
    end
end

for _, step in plan do
    if write then
        fs.mkdir(ctx, path.dirname(ctx, step.to), {parents = true})
        fs.copy_file(ctx, step.from, step.to, {overwrite = true})
    end
    io.write_line(ctx, step.line)
end
for _, file in if fs.metadata(ctx, destination) ~= nil then filesBelow(destination) else {} do
    if not wanted[file] then
        io.write_line(ctx, `extra: {file}`)
    end
end
io.write_line(ctx, if write then `copied {#plan} files` else `{#plan} files to copy (add --write)`)
