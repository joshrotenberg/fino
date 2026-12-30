--!strict
-- fino: script
-- Rename the files in a directory with a Lua pattern, and show the plan first.
-- Nothing is renamed without --write, and no file is ever overwritten.
-- Usage: fino rename-files.luau [--write] DIRECTORY PATTERN REPLACEMENT
-- Replaces: `rename -n 's/\.jpeg$/.jpg/' *.jpeg` (Perl) or a shell loop over `mv`
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local write = argv[1] == "--write"
if write then
    table.remove(argv, 1)
end
if #argv ~= 3 then
    process.exit(ctx, 2, "usage: rename-files.luau [--write] DIRECTORY PATTERN REPLACEMENT")
end
local directory, pattern, replacement = argv[1], argv[2], argv[3]

local taken: {[string]: boolean} = {}
local files: {string} = {}
for _, entry in fs.list(ctx, directory) do
    taken[entry.name] = true
    if entry.kind == "file" then
        table.insert(files, entry.name)
    end
end

-- Check the whole plan before the first rename, so a clash leaves every file in place.
local plan: {{from: string, to: string}} = {}
for _, name in files do
    local renamed, count = string.gsub(name, pattern, replacement)
    if count > 0 and renamed ~= name then
        if renamed == "" or string.find(renamed, "[/\\]") then
            error(`{name} would become "{renamed}", which is not a file name`)
        elseif taken[renamed] then
            error(`{name} would replace {renamed}`)
        end
        taken[renamed] = true
        table.insert(plan, {from = name, to = renamed})
    end
end

for _, step in plan do
    if write then
        fs.move_file(ctx, path.join(ctx, directory, step.from), path.join(ctx, directory, step.to))
    end
    io.write_line(ctx, `{step.from} -> {step.to}`)
end
io.write_line(ctx, if write then `renamed {#plan} files` else `{#plan} files to rename (add --write)`)
