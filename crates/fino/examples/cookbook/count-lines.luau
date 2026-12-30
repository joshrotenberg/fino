--!strict
-- fino: script
-- Count the lines of code below a directory by file extension, without blank lines.
-- Comments count as lines. Binary files, hidden directories and `node_modules`, `target`
-- and `dist` are skipped.
-- Usage: fino count-lines.luau [DIRECTORY]
-- Replaces: `git ls-files '*.rs' | xargs cat | grep -c '[^[:space:]]'` for each extension (shell)
local fs = require("@fino/fs")
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local ctx, argv = host.arguments(...)

type Count = {extension: string, files: number, lines: number}

local skipped = {node_modules = true, target = true, dist = true}
local counts: {[string]: Count} = {}
local total: Count = {extension = "total", files = 0, lines = 0}

-- fs.walk cannot leave out a directory, so this goes down with fs.list.
local function countDirectory(directory: string)
    for _, entry in fs.list(ctx, directory) do
        local child = path.join(ctx, directory, entry.name)
        if entry.kind == "directory" then
            if string.sub(entry.name, 1, 1) ~= "." and not skipped[entry.name] then
                countDirectory(child)
            end
        elseif entry.kind == "file" then
            local text = fs.read(ctx, child)
            if string.find(text, "\0", 1, true) == nil then
                -- Each match is the rest of a line from its first visible character.
                local _, lines = string.gsub(text, "%S[^\n]*", "")
                local extension = string.match(entry.name, "(%.[^.]+)$") or "(none)"
                local count = counts[extension] or {extension = extension, files = 0, lines = 0}
                counts[extension] = count
                for _, row in {count, total} do
                    row.files += 1
                    row.lines += lines
                end
            end
        end
    end
end
countDirectory(argv[1] or ".")

local rows: {Count} = {}
for _, count in counts do
    table.insert(rows, count)
end
table.sort(rows, function(a: Count, b: Count)
    if a.lines ~= b.lines then
        return a.lines > b.lines
    end
    return a.extension < b.extension
end)
table.insert(rows, total)
for _, row in rows do
    io.write_line(ctx, string.format("%-10s %5d files %8d lines", row.extension, row.files, row.lines))
end
