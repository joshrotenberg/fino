--!strict
-- fino: script
-- Replace a text in every file that matches a glob, and show the counts first.
-- OLD and NEW are plain text, so dots and slashes need no escapes.
-- Usage: fino replace-in-files.luau [--write] DIRECTORY GLOB OLD NEW
-- Replaces: `grep -rl --include='*.md' OLD docs | xargs sed -i 's/OLD/NEW/g'` (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local ctx, argv = host.arguments(...)

local write = argv[1] == "--write"
if write then
    table.remove(argv, 1)
end
if #argv ~= 4 then
    error("usage: replace-in-files.luau [--write] DIRECTORY GLOB OLD NEW", 0)
end
local directory, glob, old, new = argv[1], argv[2], argv[3], argv[4]
if old == "" then
    error("OLD must not be empty", 0)
end

local files = fs.glob(ctx, directory, glob)
if #files == 0 then
    error(`no file in {directory} matches {glob}`, 0)
end

local total, changed = 0, 0
for _, file in files do
    -- Splitting at the old text and joining with the new one needs no pattern escapes.
    local parts = string.split(fs.read(ctx, file), old)
    local count = #parts - 1
    if count > 0 then
        if write then
            fs.write(ctx, file, table.concat(parts, new))
        end
        io.write_line(ctx, `{file}: {count}`)
        total += count
        changed += 1
    end
end
io.write_line(ctx, if write
    then `replaced {total} in {changed} files`
    else `{total} to replace in {changed} files (add --write)`)
