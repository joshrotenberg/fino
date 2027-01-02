--!strict
-- fino: script
-- Replace a text in every file that matches a glob, and show the counts first.
-- OLD and NEW are plain text, so dots and slashes need no escapes. Binary files, `.git` and
-- bare repositories are skipped. Every file is read and checked before the first one is written.
-- Write -- before the arguments when OLD or NEW starts with a dash.
-- Exits with 1 when no file matches, and 2 for wrong usage, such as a malformed GLOB, or when the
-- files cannot be listed or changed.
-- Usage: fino replace-in-files.luau [--write] DIRECTORY GLOB OLD NEW
-- Replaces: `grep -rlI --exclude-dir=.git --include='*.md' OLD docs | xargs sed -i 's/OLD/NEW/g'` (shell)
local cli = require("@fino/cli")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "replace-in-files",
    arguments = {
        directory = cli.string({help = "Where the files are"}),
        glob = cli.string({help = "Which files, such as *.md"}),
        old = cli.string({help = "The text to look for"}),
        new = cli.string({help = "The text to put there"}),
    },
    options = {write = cli.flag({help = "Write the files, not only show the counts"})},
})
local write, directory, glob, old, new = args.write, args.directory, args.glob, args.old, args.new
if old == "" then process.exit(ctx, 2, "OLD must not be empty") end
-- True where Git keeps its data: in this directory, or in one of the LEVELS directories above it.
local function isGit(place: string, levels: number): boolean
    local ok, head = pcall(fs.metadata, ctx, path.join(ctx, place, "HEAD"))
    return path.basename(ctx, place) == ".git" or ok and head ~= nil and fs.metadata(ctx, path.join(ctx, place, "objects")) ~= nil
        or levels > 0 and isGit(path.join(ctx, place, ".."), levels - 1)
end

local there, info = pcall(fs.metadata, ctx, directory .. "/.")
if not there or info == nil or info.kind == "file" then process.exit(ctx, 2, `cannot list {directory}`) end
local matched, files = pcall(fs.glob, ctx, directory, glob)
if not matched then process.exit(ctx, 2, `{string.match(tostring(files), "[^\n]+")}`) end
local plan: {{file: string, text: string, count: number}} = {}
local total, git = 0, 0
local known: {[string]: boolean} = {}
for _, file in files do
    local parent = path.dirname(ctx, file)
    known[parent] = if known[parent] == nil then isGit(parent, 40) else known[parent]
    local skip = known[parent] or string.find(`/{file}/`, "[/\\]%.git[/\\]") ~= nil
    git += if skip then 1 else 0
    -- Splitting at the old text and joining with the new one needs no pattern escapes.
    local parts = if skip then {} else string.split(fs.read(ctx, file), old)
    if #parts > 1 and string.find(table.concat(parts), "\0", 1, true) then
        io.write_error_line(ctx, `skipped {file}: it is a binary file`)
    elseif #parts > 1 then
        if assert(fs.metadata(ctx, file)).readonly then
            process.exit(ctx, 2, `{file} is read-only, so no file was changed`)
        end
        table.insert(plan, {file = file, text = table.concat(parts, new), count = #parts - 1})
        total += #parts - 1
    end
end
if #files == 0 then
    process.exit(ctx, 1, `no file in {directory} matches {glob}`)
elseif git > 0 then
    io.write_error_line(ctx, `skipped {git} files that belong to Git`)
end
for index, step in plan do
    local ok = pcall(function() if write then fs.write(ctx, step.file, step.text) end end)
    if not ok then
        process.exit(ctx, 2, `cannot write {step.file}; only the {index - 1} files above were changed`)
    end
    io.write_line(ctx, `{step.file}: {step.count}`)
end
io.write_line(ctx, if write then `replaced {total} in {#plan} files` else `{total} to replace in {#plan} files (add --write)`)
