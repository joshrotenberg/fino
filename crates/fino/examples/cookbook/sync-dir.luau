--!strict
-- fino: script
-- Copy the new and changed files of a directory to another one, and leave extra files there alone.
-- Files are compared by content. Links, empty directories and `.git` are left out. Nothing is written
-- without --write. Extra files are not listed: compare-dirs.luau shows them. SOURCE and DESTINATION
-- must not overlap, which is checked by name: give no link that leads back into the other one.
-- Usage: fino sync-dir.luau [--write] SOURCE DESTINATION
-- Replaces: `rsync -rcni --exclude=.git SOURCE/ DESTINATION/`, then again without `-n` (shell)
local env = require("@fino/env")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local ctx, argv = host.arguments(...)

local write = argv[1] == "--write"
if #argv ~= (if write then 3 else 2) then
    error("usage: sync-dir.luau [--write] SOURCE DESTINATION", 0)
end
local source, destination = argv[#argv - 1], argv[#argv]
local function full(place: string): string
    return path.join(ctx, path.normalize(ctx, path.join(ctx, env.get(ctx, "PWD") or "/", place)), "")
end
-- True where Git keeps its data: in this directory, or in one of the LEVELS directories above it.
local function isGit(directory: string, levels: number): boolean
    local ok, head = pcall(fs.metadata, ctx, path.join(ctx, directory, "HEAD"))
    return path.basename(ctx, directory) == ".git" or ok and head ~= nil and fs.metadata(ctx, path.join(ctx, directory, "objects")) ~= nil
        or levels > 0 and isGit(path.join(ctx, directory, ".."), levels - 1)
end
local a, b = full(source), full(destination)
if string.sub(a, 1, #b) == b or string.sub(b, 1, #a) == a or isGit(destination, 40) then
    error(`{destination} overlaps with {source} or belongs to Git`, 0)
end
-- The whole tree is read and checked before the first copy.
local plan: {{from: string, to: string, line: string}} = {}
for entry in fs.walk(ctx, source) do
    local file = string.sub(entry.path, #path.join(ctx, source, "") + 1)
    local link = entry.kind ~= "directory" and entry.kind ~= "file"
    if link or string.find(`/{file}/`, "[/\\]%.git[/\\]") then continue end
    local to = path.join(ctx, destination, file)
    local old = fs.metadata(ctx, to)
    if old ~= nil and old.kind ~= entry.kind then
        error(`{to} is a {old.kind}, not a {entry.kind}`, 0)
    elseif entry.kind == "directory" and isGit(to, 0) then
        error(`{to} belongs to Git`, 0)
    elseif entry.kind == "file" and fs.read(ctx, entry.path) ~= (if old == nil then nil else fs.read(ctx, to)) then
        if old ~= nil and old.readonly then
            error(`{to} is read-only`, 0)
        end
        table.insert(plan, {from = entry.path, to = to, line = `{if old == nil then "new" else "changed"}: {file}`})
    end
end
for _, step in plan do
    if write then
        fs.mkdir(ctx, path.dirname(ctx, step.to), {parents = true})
        fs.copy_file(ctx, step.from, step.to, {overwrite = true})
    end
    io.write_line(ctx, step.line)
end
io.write_line(ctx, if write then `copied {#plan} files` else `{#plan} files to copy (add --write)`)
