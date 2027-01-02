--!strict
-- fino: script
-- Rename the files in a directory with a Lua pattern, and show the plan first.
-- Nothing is renamed without --write, and no file is ever overwritten.
-- Write -- before the arguments when REPLACEMENT starts with a dash.
-- Exits with 1 when DIRECTORY cannot be listed or a new name cannot be used, and 2 for wrong usage,
-- such as a malformed PATTERN.
-- Usage: fino rename-files.luau [--write] DIRECTORY PATTERN REPLACEMENT
-- Replaces: `rename -n 's/\.jpeg$/.jpg/' *.jpeg` (Perl) or a shell loop over `mv`
local cli = require("@fino/cli")
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local process = require("@fino/process")
local ctx, argv = host.arguments(...)

local args = cli.parse(ctx, argv, {
    name = "rename-files",
    arguments = {
        directory = cli.string({help = "Where the files are"}),
        pattern = cli.string({help = "Lua pattern for a part of the name"}),
        replacement = cli.string({help = "What to put there"}),
    },
    options = {write = cli.flag({help = "Rename the files, not only show the plan"})},
})
local write, directory, pattern, replacement = args.write, args.directory, args.pattern, args.replacement

local taken: {[string]: boolean} = {}
local files: {string} = {}
local listed, entries = pcall(fs.list, ctx, directory)
if not listed then process.exit(ctx, 1, `cannot list {directory}`) end
for _, entry in entries do
    taken[entry.name] = true
    if entry.kind == "file" then
        table.insert(files, entry.name)
    end
end

-- Check the whole plan before the first rename, so a clash leaves every file in place.
local plan: {{from: string, to: string}} = {}
for _, name in files do
    local valid, renamed, count = pcall(string.gsub, name, pattern, replacement, nil)
    if not valid then
        process.exit(ctx, 2, `bad PATTERN or REPLACEMENT: {renamed}`)
    end
    if count > 0 and renamed ~= name then
        if renamed == "" or string.find(renamed, "[/\\]") then
            process.exit(ctx, 1, `{name} would become "{renamed}", which is not a file name`)
        elseif taken[renamed] then
            process.exit(ctx, 1, `{name} would replace {renamed}`)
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
