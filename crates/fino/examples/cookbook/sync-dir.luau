--!strict
-- fino: script
-- Copy the new and changed files of a directory to another one, and leave extra files there alone.
-- Files are compared by content. Links, empty directories and `.git` are left out. Nothing is written
-- without --write. The directories must not overlap. To make sure of that, a path that starts with
-- `..` or goes through a link is refused, and so is one full path with one relative path.
-- A run that is killed can leave a `.fino-copy-*` file in DESTINATION: delete it by hand.
-- Exits with 1 when a read-only file was not copied, and 2 for wrong usage, such as a SOURCE that is missing or is a file, or paths that are refused.
-- Usage: fino sync-dir.luau [--write] SOURCE DESTINATION
-- Replaces: `rsync -rcni --exclude=.git SOURCE/ DESTINATION/`, then again without `-n` (shell)
local cli = require("@fino/cli")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "sync-dir",
    arguments = {
        source = cli.string({help = "The directory to copy from"}),
        destination = cli.string({help = "The directory to copy to"}),
    },
    options = {write = cli.flag({help = "Copy the files, not only list them"})},
})
local write = args.write
local source, destination = path.normalize(ctx, args.source), path.normalize(ctx, args.destination)
-- True where Git keeps its data: in this directory, or in one of the LEVELS directories above it.
local function isGit(directory: string, levels: number): boolean
    local ok, head = pcall(fs.metadata, ctx, path.join(ctx, directory, "HEAD"))
    return path.basename(ctx, directory) == ".git" or ok and head ~= nil and fs.metadata(ctx, path.join(ctx, directory, "objects")) ~= nil
        or levels > 0 and isGit(path.join(ctx, directory, ".."), levels - 1)
end
-- The path to compare: with a separator at the end, and in lower case because some systems ignore case.
local function plain(place: string): string
    local up, info = path.dirname(ctx, place), fs.metadata(ctx, place)
    if place == ".." or info ~= nil and info.kind == "symlink" then process.exit(ctx, 2, `{place} is a link or outside: use the full path without links`) end
    if up ~= place then plain(up) end
    return if place == "." then "" else string.lower(path.join(ctx, place, ""))
end
local a, b = plain(source), plain(destination)
local mixed = (path.join(ctx, "x", source) == source) ~= (path.join(ctx, "x", destination) == destination)
if mixed or string.sub(a, 1, #b) == b or string.sub(b, 1, #a) == a or isGit(source, 0) or isGit(destination, 40) then
    process.exit(ctx, 2, `{destination} overlaps with {source}, only one is a full path, or one belongs to Git`)
end
local there, info = pcall(fs.metadata, ctx, source .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 2, `cannot list {source}`) end
-- The whole tree is read and checked before the first copy.
local plan: {{from: string, to: string, line: string}} = {}
local readOnly = table.clone(plan)
for entry in fs.walk(ctx, source) do
    local file = string.sub(entry.path, #path.join(ctx, source, "") + 1)
    if entry.kind == "symlink" or entry.kind == "other" or string.find(`/{file}/`, "[/\\]%.git[/\\]") then continue end
    local to = path.join(ctx, destination, file)
    local old = fs.metadata(ctx, to)
    if old ~= nil and old.kind ~= entry.kind then
        process.exit(ctx, 2, `{to} is a {old.kind}, not a {entry.kind}`)
    elseif entry.kind == "directory" and (isGit(entry.path, 0) or isGit(to, 0)) then
        process.exit(ctx, 2, `{file} is a bare Git repository, so nothing was copied: use git clone --mirror`)
    elseif entry.kind == "file" and fs.read(ctx, entry.path) ~= (if old == nil then nil else fs.read(ctx, to)) then
        local step = {from = entry.path, to = to, line = `{if old == nil then "new" else "changed"}: {file}`}
        table.insert(if old ~= nil and old.readonly then readOnly else plan, step)
    end
end
for _, step in plan do
    if write then fs.mkdir(ctx, path.dirname(ctx, step.to), {parents = true}) end
    if write then fs.copy_file(ctx, step.from, step.to, {overwrite = true}) end
    io.write_line(ctx, step.line)
end
io.write_line(ctx, if write then `copied {#plan} files` else `{#plan} files to copy (add --write)`)
for _, step in readOnly do io.write_error_line(ctx, `skipped {step.to}: it is read-only`) end
if #readOnly > 0 then process.exit(ctx, 1, `{#readOnly} changed files were not copied`) end
